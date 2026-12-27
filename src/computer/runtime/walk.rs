//! A seeded random walk over every way a request reaches the helper: CLI and MCP, reads, actions, waits, the foreground
//! fallback, the clipboard and the typing question, through the real transport and relay, with a fake helper and fake
//! answers about the screen and the person. While it goes, the screen locks and unlocks, the person comes and goes, the
//! helper is late, does not come up or dies, the relay is stopped, replaced or killed, and the client gives up.
//!
//! The rule, checked at every request the helper receives and at every answer: what reads or acts was preceded by a check
//! for that very request, made once that helper was ready, whose answer allowed it; a refusal for the screen is the
//! command's last step; and no answer says "not sent" of something the helper received, or leaves out an action's receipt.
//!
//! `COMPUTER_WALK_SEED=<n>[,<n>]` walks those seeds only; `COMPUTER_WALK_SEEDS=<count>` more of them. A seed decides what
//! happens; the waits run on the real clock, so a repeat can take a step more or fewer.
use super::*;
use super::super::{attribute_with, dispatch, foreground::{Mode, reason, test_gate}, mcp, record};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

const APP: &str = "com.apple.TextEdit";
const COMMANDS: [&[&str]; 22] = [
    &["capabilities"], &["list-apps"], &["list-windows"], &["get-app-state"],
    &["get-app-state", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["get-app-state", "--wait-for", "Ready", "--wait-for-window", "Done", "--timeout-ms", "T"],
    &["get-app-state", "--wait-for", "Ready", "--foreground-fallback", "--timeout-ms", "T"],
    &["get-app-state", "--wait-for", "Ready", "--foreground-fallback", "--timeout-ms", "T"],
    &["get-app-state", "--wait-for", "Ready", "--foreground-fallback", "--timeout-ms", "T"],
    &["get-app-state", "--restore-window", "--idle-wait-ms", "20"],
    &["get-app-state", "--restore-window", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["click", "--x", "1", "--y", "1"],
    &["click", "--x", "1", "--y", "1", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["click", "--x", "1", "--y", "1", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["click", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "T"],
    &["click", "--x", "1", "--y", "1", "--wait-for-window", "Done", "--timeout-ms", "T"],
    &["click", "--x", "1", "--y", "1", "--restore-window", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["paste-text", "--text", "x", "--idle-wait-ms", "20"], &["paste-text", "--text", "x", "--wait-for", "Ready", "--timeout-ms", "T"],
    &["hotkey", "--key", "cmd+c", "--idle-wait-ms", "20"], &["type-text", "--text", "x"], &["stop"],
];

/// What the walk must have been through, or it proves little: `<step>: <what became of it>`; `*` for any step.
const MATTERS: [&str; 40] = [
    "cli: went", "mcp: went", "cli: screen_locked", "mcp: screen_locked",
    "the handshake: went on a locked screen", "unknown lock: went in the desktop session", "unknown lock: refused outside it",
    "the helper started: the screen locked meanwhile", "the helper started: the person came back meanwhile",
    "the request: went", "the request: screen_locked", "the request: user_active", "the request: relay_unavailable",
    "the typing question: went", "the typing question: screen_locked", "the windows before: went", "the windows before: screen_locked",
    "the window check: went", "the window check: screen_locked", "the window check: screen_locked, after an action",
    "a poll: went", "a poll: screen_locked", "a poll: screen_locked, after an action",
    "*: relay_unavailable", "*: relay_unavailable, after an action", "*: cancelled_before_send", "the client: gave up after an action", "the answer: screen_locked, with the receipt",
    "the answer: relay_unavailable, with the receipt", "the answer: cancelled_before_send, with the receipt", "the fallback: went", "the fallback: screen_locked", "the fallback: user_active", "the retry: went",
    "the helper: died on a request", "the helper: died after an answer", "the helper: did not come up",
    "the relay: stopped by another conversation", "the relay: replaced by another conversation", "the relay: killed",
];

/// mulberry32, as the app's walks use it.
struct Random(u32);
impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let mut t = (self.0 ^ (self.0 >> 15)).wrapping_mul(self.0 | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        t ^ (t >> 14)
    }
    fn one_in(&mut self, n: u32) -> bool { self.next().is_multiple_of(n) }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.next() as usize % of.len()] }
}

#[derive(Debug)]
#[allow(dead_code)] // Read where a broken rule prints them.
enum Event {
    Command(String),
    /// A request the command hands to the transport, and what it is for.
    Step { what: &'static str, method: String },
    /// The answers the checks got.
    Lock(Option<bool>),
    Idle(f64),
    /// The helper answered the relay's handshake.
    Ready,
    Received(String),
    Refused(String),
    Happened(&'static str),
}

struct State {
    random: Random,
    log: Vec<Event>,
    locked: Option<bool>,
    idle: f64,
    /// The MCP call being made, and whether its client has given up on it.
    call: u64,
    given_up: bool,
    /// Since the command started: the method it is about, whether the helper received that, and an action's receipt.
    method: String,
    received: bool,
    receipt: bool,
    helper_up: bool,
    killed: bool,
    broken: Option<String>,
    reached: BTreeMap<String, usize>,
}

impl State {
    fn reach(&mut self, what: String) { *self.reached.entry(what).or_default() += 1; }
    fn happened(&mut self, who: &str, what: &'static str) { self.reach(format!("{who}: {what}")); self.log.push(Event::Happened(what)); }
    fn broke(&mut self, rule: String) { self.broken.get_or_insert(rule); }
    fn last(&self, is: impl Fn(&Event) -> bool) -> Option<usize> { self.log.iter().rposition(is) }
}

#[derive(Clone)]
struct World {
    home: PathBuf,
    mcp: bool,
    desktop: bool,
    mode: Mode,
    state: Arc<Mutex<State>>,
    /// The MCP client gives up on the call with this id (`Server::gives_up`).
    cancel: Arc<Mutex<Option<Box<dyn Fn(u64) + Send>>>>,
}

impl World {
    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    /// Something may happen on the Mac at this moment: more often once the command's own request has gone, or few
    /// commands would get that far.
    fn tick(&self) {
        let odds = if self.state().received { 3 } else { 10 };
        self.happens(odds);
    }

    fn happens(&self, odds: u32) {
        let mut s = self.state();
        if !s.random.one_in(odds) { return; }
        match s.random.next() % 14 {
            0 | 1 => { s.locked = Some(true); s.log.push(Event::Happened("locked")); }
            2 | 3 => { s.locked = Some(false); s.log.push(Event::Happened("unlocked")); }
            4 => { s.locked = None; s.log.push(Event::Happened("macOS does not say")); }
            5..=7 => { s.idle = 0.5; s.log.push(Event::Happened("the person is active")); }
            8..=10 => { s.idle = 100.0; s.log.push(Event::Happened("the person is away")); }
            _ if self.mcp && !s.given_up => {
                s.given_up = true;
                s.log.push(Event::Happened("the client gave up"));
                let call = s.call;
                drop(s);
                if let Some(cancel) = &*self.cancel.lock().unwrap() { cancel(call); }
            }
            _ => {}
        }
    }

    fn gate(&self) -> Gate {
        let (screen, person, sleeper) = (self.clone(), self.clone(), self.clone());
        Gate {
            mode: self.mode, typing_wait: true,
            in_desktop_session: if self.desktop { || true } else { || false },
            screen_locked: Box::new(move || { screen.tick(); let mut s = screen.state(); let answer = s.locked; s.log.push(Event::Lock(answer)); answer }),
            person_idle: Box::new(move || {
                person.tick();
                let mut s = person.state();
                let answer = s.idle;
                s.log.push(Event::Idle(answer));
                // Back just after having been found away: what the check before the write is for.
                if s.random.one_in(4) { s.idle = 0.5; s.log.push(Event::Happened("the person is active")); }
                Some(answer)
            }),
            sleep: Box::new(move |time| { sleeper.tick(); std::thread::sleep(time.min(Duration::from_millis(2))); }),
            ..test_gate(self.mode, vec![])
        }
    }

    fn start(&self, log: &Path) -> Result<Started, String> {
        let comes_up = { let mut s = self.state(); let odds = if s.received { 3 } else { 8 }; !s.random.one_in(odds) };
        let (world, log) = (self.clone(), log.to_path_buf());
        let relay = std::thread::spawn(move || {
            let (helpers, desktop) = (world.clone(), world.desktop);
            let open = move |args: &[&std::ffi::OsStr]| {
                let (world, socket) = (helpers.clone(), PathBuf::from(args[1]));
                // Of the desktop session's `open -W`, which ends with the helper: this ends when `held` is dropped.
                let (held, ends) = UnixStream::pair().unwrap();
                std::thread::spawn(move || { let _held = held; if comes_up { world.helper(&socket); } else { world.state().happened("the helper", "did not come up"); } });
                let mut command = Command::new("/bin/sh");
                command.args(["-c", if desktop { "read ended <&2" } else { "exit 0" }]).stderr(std::os::fd::OwnedFd::from(ends));
                command
            };
            let launcher = Launcher { open: Box::new(open), desktop: LazyCell::new(if desktop { || true } else { || false }),
                limit: if comes_up { START_LIMIT } else { Duration::from_millis(100) } };
            if let Err(e) = serve_in(&world.home, || Native::start(&world.home, &launcher)) {
                let _ = OpenOptions::new().create(true).append(true).open(log).and_then(|mut log| writeln!(log, "shifu: {e}"));
            }
        });
        Ok(Box::new(move || !relay.is_finished()))
    }

    fn helper(&self, socket: &Path) {
        let late = self.state().random.next() % 30;
        std::thread::sleep(Duration::from_millis(late.into()));
        self.tick();
        let Ok(listener) = UnixListener::bind(socket) else { return };
        let Ok((stream, _)) = listener.accept() else { return };
        let mut first = true;
        loop {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).unwrap_or(0) == 0 { break; }
            let request: Value = serde_json::from_str(&line).unwrap();
            if first {
                // It takes its time over the first answer too, with something happening meanwhile.
                let slow = self.state().random.next() % 30;
                std::thread::sleep(Duration::from_millis(slow.into()));
                self.happens(2);
            } else { self.tick(); }
            let fate = {
                let mut s = self.state();
                if first { s.helper_up = true; s.log.push(Event::Ready); } else { self.receives(&mut s, &request); }
                s.random.next() % if first { 40 } else { 60 }
            };
            match fate {
                0 | 1 => { self.state().happened("the helper", "died on a request"); break; }
                2 if !first => { let mut s = self.state(); s.killed = true; s.happened("the relay", "killed"); break; }
                _ => {}
            }
            let answer = self.answer(&request);
            if writeln!(&stream, "{answer}").is_err() { break; }
            first = false;
            if fate == 3 { self.state().happened("the helper", "died after an answer"); break; }
        }
        self.state().helper_up = false;
    }

    /// The rule for one request the helper received.
    fn receives(&self, s: &mut State, request: &Value) {
        let method = request["method"].as_str().unwrap().to_string();
        let step = s.last(|e| matches!(e, Event::Step { .. }));
        let what = match step.map(|at| &s.log[at]) { Some(Event::Step { what, method: asked }) if *asked == method => *what, _ => "" };
        // Also asked by another conversation (`others`).
        if method == "handshake" {
            if s.locked == Some(true) { s.reach("the handshake: went on a locked screen".into()); }
            s.log.push(Event::Received(method));
            return;
        }
        let ready = s.last(|e| matches!(e, Event::Ready));
        // What was asked and answered for this request, with the helper that receives it ready.
        let asked = step.max(ready).unwrap_or(0);
        let checks: Vec<&Event> = s.log[asked..].iter().collect();
        let lock = checks.iter().rev().find_map(|e| if let Event::Lock(answer) = e { Some(*answer) } else { None });
        let idle = checks.iter().rev().find_map(|e| if let Event::Idle(seconds) = e { Some(*seconds) } else { None });
        let twice = checks.iter().any(|e| matches!(e, Event::Received(_)));
        // The last look at the caller comes after the one at the screen.
        let looked = s.last(|e| matches!(e, Event::Lock(_))).unwrap_or(0);
        let gave_up = s.log[..looked].iter().rev().take_while(|e| !matches!(e, Event::Command(_))).any(|e| matches!(e, Event::Happened("the client gave up")));
        let takes = reason(&method, &request["params"]);
        let broken = match lock {
            _ if what.is_empty() || twice => Some("without a step of its own"),
            None => Some("without asking whether the screen is locked"),
            Some(Some(true)) => Some("on a locked screen"),
            Some(None) if !self.desktop => Some("with the lock unknown outside the desktop session"),
            _ if takes.is_some() && self.mode == Mode::Never => Some("though this Mac's setting forbids the foreground"),
            _ if takes.is_some() && idle.is_none() => Some("without asking whether the person is away"),
            _ if takes.is_some() && idle < Some(10.0) => Some("while the person was active"),
            _ if gave_up => Some("for a client that had given up"),
            _ => None,
        };
        if let Some(broken) = broken { s.broke(format!("the helper received {method} ({}) {broken}", takes.unwrap_or("background"))); }
        if lock == Some(None) { s.reach("unknown lock: went in the desktop session".into()); }
        s.reach(format!("{what}: went"));
        s.reach(format!("{}: went", if self.mcp { "mcp" } else { "cli" }));
        if method == s.method { s.received = true; }
        s.log.push(Event::Received(method));
    }

    fn answer(&self, request: &Value) -> Value {
        let mut s = self.state();
        let window = |id: u64, title: &str| json!({"id":id,"title":title});
        let result = match request["method"].as_str().unwrap() {
            "handshake" => json!({"supports":{"safety":{"stopBetweenSteps":true,"grantScope":true},"windows":{"offscreenDiscovery":true},"observation":{"screenshotOptions":true},
                "input":{"foregroundRestore":true},"actions":{"dispatchTargetWindowId":true,"snapshotBinding":true}}}),
            "typingState" => json!({"pid":42,"typing":s.random.one_in(3),"secondsSinceKey":0.5}),
            "listApps" => json!({"apps":[]}),
            "listWindows" => json!({"app":{"pid":42},"windows":if s.random.one_in(4) { vec![window(7, "Main"), window(9, "Done")] } else { vec![window(7, "Main")] }}),
            method => {
                if method == "getAppState" && s.random.one_in(10) { return json!({"id":request["id"],"ok":false,"error":{"code":"window_not_found","message":"no window"}}); }
                let mut result = json!({"snapshot":{"id":"s1","app":{"name":"Fixture","pid":42},"window":window(7, "Main"),"treeText":if s.random.one_in(5) { "1 button Ready" } else { "1 button Busy" },
                    "truncation":{"truncated":false,"maxDepthReached":false}}});
                if method != "getAppState" { result["action"] = json!({"targetWindowId":7,"verification":{"state":"unverified"}}); }
                result
            }
        };
        json!({"id":request["id"],"ok":true,"result":result})
    }

    /// Another conversation stops the relay, as an update does, or stops it and starts one of its own.
    fn others(&self) {
        let what = { let mut s = self.state(); let odds = if s.received { 8 } else { 24 }; s.random.next() % odds };
        if what > 1 || !relay_running(&self.home) { return; }
        // As `call_in` does next: the relay need not wait for this command to confirm its last answer.
        acknowledge(false);
        self.state().happened("the relay", if what == 0 { "stopped by another conversation" } else { "replaced by another conversation" });
        std::thread::scope(|scope| { scope.spawn(|| {
            for method in ["stop", "handshake"].iter().take(1 + what as usize) {
                let _ = call_in(&self.home, |log| self.start(log), json!({"id":3,"method":method,"params":{}}), &test_gate(Mode::WhenIdle, vec![]));
                if *method == "stop" { self.ended(); }
            }
        }); });
    }

    fn ended(&self) {
        let until = Instant::now() + Duration::from_secs(20);
        while relay_running(&self.home) && Instant::now() < until { std::thread::sleep(Duration::from_millis(2)); }
    }

    /// `runtime::call` for one step of the command.
    fn call(&self, request: Value, gate: &Gate) -> Result<Value, String> {
        self.tick();
        self.others();
        let method = request["method"].as_str().unwrap().to_string();
        let what = {
            let mut s = self.state();
            let before = s.log.iter().rev().take_while(|e| !matches!(e, Event::Command(_))).find_map(|e| if let Event::Step { what, .. } = e { Some(*what) } else { None });
            let refused = s.log.iter().rev().take_while(|e| !matches!(e, Event::Step { .. } | Event::Command(_))).find_map(|e| if let Event::Refused(code) = e { Some(code.clone()) } else { None });
            let what = match method.as_str() {
                "handshake" => "the handshake",
                "typingState" => "the typing question",
                "listWindows" if s.method != method => if s.received { "the window check" } else { "the windows before" },
                _ if request["params"]["briefForeground"] == true => "the fallback",
                _ if refused.is_some() && before == Some("the fallback") => "the retry",
                _ if before.is_none() || !s.received && method == s.method => "the request",
                _ => "a poll",
            };
            if let Some(code) = refused && !(code == "user_active" && what == "the retry") { s.broke(format!("{what} was made after a refusal ({code})")); }
            s.log.push(Event::Step { what, method });
            what
        };
        let mut answer = call_in(&self.home, |log| self.start(log), request, gate);
        if std::mem::take(&mut self.state().killed) {
            // The caller of a killed relay reads the end of the connection; the relay's socket stays behind.
            answer = Err("the relay is gone".into());
            self.ended();
            drop(UnixListener::bind(self.home.join("bridge.sock")));
        }
        let mut s = self.state();
        if let Ok(answer) = &answer {
            if !answer["result"]["action"].is_null() { s.receipt = true; }
            if answer["result"]["notSent"] == true {
                let code = answer["error"]["code"].as_str().unwrap().to_string();
                let started = s.last(|e| matches!(e, Event::Ready)) > s.last(|e| matches!(e, Event::Step { .. }));
                let unknown = matches!(s.log.iter().rev().find(|e| matches!(e, Event::Lock(_))), Some(Event::Lock(None)));
                match code.as_str() {
                    "screen_locked" => {
                        if started { s.reach("the helper started: the screen locked meanwhile".into()); }
                        if unknown { s.reach("unknown lock: refused outside it".into()); }
                        s.reach(format!("{}: screen_locked", if self.mcp { "mcp" } else { "cli" }));
                    }
                    "user_active" if started => s.reach("the helper started: the person came back meanwhile".into()),
                    _ => {}
                }
                let after = if s.receipt { ", after an action" } else { "" };
                s.reach(format!("{what}: {code}{after}"));
                s.log.push(Event::Refused(code));
            }
        }
        drop(s);
        self.tick();
        answer
    }

    /// The rule for the command's answer.
    fn answered(&self, answer: Option<Result<Value, String>>) -> Result<(), String> {
        let mut s = self.state();
        if let Some(answer) = answer {
            let told = match &answer { Ok(answer) => answer.to_string(), Err(e) => e.clone() };
            if s.received && let Some(lie) = ["notSent", "什么都没有", "未发送", "没有发出"].iter().find(|lie| told.contains(**lie)) { s.broke(format!("the answer says {lie} of what the helper received: {told}")); }
            if s.receipt && let Some(why) = answer.as_ref().ok().and_then(|a| a["error"]["reason"].as_str()) { s.reach(format!("the answer: {why}, with the receipt")); }
            if s.receipt && answer.as_ref().map_or(true, |a| a["result"]["action"].is_null()) { s.broke(format!("the answer leaves out the action's receipt: {told}")); }
            if s.method != "stop" && s.method != "handshake" && !s.received && answer.is_ok_and(|a| a["ok"] == true) { s.broke(format!("the answer says it went, and the helper received nothing: {told}")); }
        } else {
            let when = if s.receipt { "gave up after an action" } else { "gave up" };
            s.happened("the client", when);
        }
        s.broken.take().map_or(Ok(()), Err)
    }
}

/// The command line's words as an MCP tool and its arguments.
fn tool(words: &[String]) -> (String, Value) {
    let mut arguments = json!({});
    let mut words = words.iter().peekable();
    let name = words.next().unwrap().replace("get-app-state", "get_window_state").replace('-', "_");
    while let Some(flag) = words.next() {
        let value = words.next_if(|next| !next.starts_with("--"));
        arguments[flag.trim_start_matches("--").replace('-', "_")] = value.map_or(json!(true), |v| v.parse::<u64>().map_or(json!(v), |n| json!(n)));
    }
    (name, arguments)
}

fn walk(seed: u32) -> Result<BTreeMap<String, usize>, String> {
    let mut random = Random(seed);
    // In /tmp, as a socket's path must stay short.
    let home = crate::test_common::test_dir::TestDir::create(PathBuf::from(format!("/tmp/shifu-walk-{}-{seed}", std::process::id()))).unwrap();
    let world = World {
        home: home.to_path_buf(), mcp: random.one_in(2), desktop: random.one_in(2), mode: if random.one_in(10) { Mode::Never } else { Mode::WhenIdle },
        state: Arc::new(Mutex::new(State { random: Random(seed), log: vec![], locked: Some(false), idle: 100.0, call: 0, given_up: false, method: String::new(),
            received: false, receipt: false, helper_up: true, killed: false, broken: None, reached: BTreeMap::new() })),
        cancel: Default::default(),
    };
    let name = format!("walk-{seed}");
    let (fixed, token) = (record::fixed_dir().unwrap(), super::tests::granted(&name));
    let (gates, calls, ensures) = (world.clone(), world.clone(), world.clone());
    let mut server = mcp::Server::new(name.clone(), mcp::Backend {
        call: Box::new(move |request, gate| calls.call(request, gate)),
        gate: Box::new(move || Ok(gates.gate())),
        persist: Box::new(|_| true),
        acknowledge: Box::new(acknowledge),
        doctor: Box::new(|| Ok(json!({"ok":true}))),
        dispatch: mcp::record_dispatch(fixed.clone(), Some(name.clone()), token.clone(), Box::new(move |gate| ensure_current_in(&ensures.home, gate))),
    });
    *world.cancel.lock().unwrap() = Some(Box::new(server.gives_up()));
    for command in 0..12 {
        // A relay whose helper is gone is ending: the next command does not race with that.
        if !world.state().helper_up { world.ended(); }
        // Its own numbers, so that a step more or fewer in one command changes no other.
        let mut random = Random(seed.wrapping_mul(1000).wrapping_add(command));
        let mut words: Vec<String> = random.pick(&COMMANDS).iter().map(|w| if *w == "T" { random.pick(&["0", "120", "250", "250"]) } else { *w }.to_string()).collect();
        if !matches!(words[0].as_str(), "capabilities" | "list-apps" | "stop") { words.extend(["--app".into(), APP.into()]); }
        let mcp = world.mcp && words[0] != "stop";
        let mut request = super::super::request(&words, &name).unwrap();
        {
            let mut s = world.state();
            s.locked = random.pick(&[Some(false), Some(false), Some(false), Some(false), None, None, Some(true)]);
            s.idle = random.pick(&[100.0, 100.0, 100.0, 0.5]);
            s.random = random;
            (s.call, s.given_up, s.received, s.receipt) = (command.into(), false, false, false);
            s.method = request["method"].as_str().unwrap().into();
            s.log.push(Event::Command(words.join(" ")));
        }
        let answer = if mcp {
            let (name, arguments) = tool(&words);
            server.tool(command.into(), &name, arguments).map(Ok)
        } else {
            // As `computer::run`.
            let gate = world.gate();
            let stopped = attribute_with(&mut request, Some(&name), Some(&token), &fixed, record::read_control(&fixed));
            request["grantTokens"] = json!([token]);
            let ensured = if gate.screen_refusal(&request).is_none() { ensure_current_in(&world.home, &gate) } else { Ok(()) };
            Some(ensured.and_then(|()| dispatch(request, &gate, &fixed, stopped, |request, gate| world.call(request, gate))).inspect(|_| acknowledge(true)))
        };
        world.answered(answer).map_err(|rule| {
            let s = world.state();
            let from = s.last(|e| matches!(e, Event::Command(_))).unwrap();
            format!("command {command} ({}, {}): {rule}\nafter: {:?}", if mcp { "MCP" } else { "CLI" }, if world.desktop { "desktop session" } else { "another session" }, &s.log[from..])
        })?;
    }
    let _ = call_in(&world.home, |_| unreachable!(), json!({"id":4,"method":"stop","params":{}}), &test_gate(Mode::WhenIdle, vec![]));
    world.ended();
    assert!(!relay_running(&world.home), "seed {seed}: a relay is left");
    let reached = std::mem::take(&mut world.state().reached);
    Ok(reached)
}

/// Walks the seeds, many at a time as they mostly wait, and adds up what they reached. Returns the rules that broke.
fn walk_all(seeds: &[u32], reached: &mut BTreeMap<String, usize>) -> BTreeMap<u32, String> {
    let next = Mutex::new(seeds.iter());
    let walked = std::thread::scope(|scope| {
        let walkers: Vec<_> = (0..24).map(|_| scope.spawn(|| {
            let mut walked = Vec::new();
            loop {
                let Some(&seed) = next.lock().unwrap().next() else { return walked };
                walked.push((seed, std::panic::catch_unwind(|| walk(seed)).unwrap_or_else(|_| Err("panicked".into()))));
            }
        })).collect();
        walkers.into_iter().flat_map(|walker| walker.join().unwrap()).collect::<Vec<_>>()
    });
    walked.into_iter().filter_map(|(seed, walk)| match walk {
        Ok(states) => { for (state, times) in states { *reached.entry(state).or_default() += times; } None }
        Err(rule) => Some((seed, rule)),
    }).collect()
}

#[test]
fn whatever_happens_the_helper_receives_only_what_was_checked_for() {
    let given = |name: &str| std::env::var(name).ok().map(|seeds| seeds.split(',').map(|seed| seed.trim().parse().unwrap()).collect::<Vec<u32>>());
    let (named, count) = (given("COMPUTER_WALK_SEED"), given("COMPUTER_WALK_SEEDS").map_or(96, |count| count[0]));
    let mut seeds = named.clone().unwrap_or_else(|| (1..=count).collect());
    let mut reached = BTreeMap::new();
    // A slow Mac gets fewer polls out of a wait: further seeds then, up to a limit, until all that matters was reached.
    for last in (count + 48..=count + 480).step_by(48) {
        let failed = walk_all(&seeds, &mut reached);
        let first: Vec<String> = failed.iter().take(3).map(|(seed, rule)| format!("COMPUTER_WALK_SEED={seed}: {rule}")).collect();
        assert!(failed.is_empty(), "{} of {} seeds failed; the first of them:\n{}", failed.len(), seeds.len(), first.join("\n\n"));
        let missed: Vec<&&str> = MATTERS.iter().filter(|state| !reached.keys().any(|r| r == **state || state.strip_prefix('*').is_some_and(|end| r.ends_with(end)))).collect();
        if named.is_some() || missed.is_empty() { println!("{} seeds, the last of them {:?}, reached {reached:#?}", seeds.len(), seeds.last()); return; }
        println!("not reached yet: {missed:?}");
        seeds = (last - 47..=last).collect();
    }
    panic!("the walk never reached all that matters; it reached {reached:#?}");
}
