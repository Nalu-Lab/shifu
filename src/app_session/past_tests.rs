use super::*;
use crate::hook::{HookInput, apply_event, parse_input};
use crate::test_common::test_dir::{TestDir, root};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What the running system would say of a conversation.
#[derive(Clone, Copy, Default, PartialEq)]
struct Body {
    /// Its pane is there, with its program in it.
    live: bool,
    input: Input,
    /// Unanswered question tools in its transcript that no hook reported.
    questions: usize,
    /// Its transcript cannot be read now.
    unread: bool,
    /// A computer-use approval that waits for the person.
    approval: bool,
    /// Its program has not said yet that it is the conversation it was woken for (`World::attempt`).
    unproven: bool,
}

/// What its terminal shows of its input box.
#[derive(Clone, Copy, Default, PartialEq)]
enum Input {
    #[default]
    Empty,
    /// One of `DRAFTS`, typed and not sent.
    Draft(usize),
    /// Not drawn yet, or drawn over: an agent that starts shows its history first.
    Undrawn,
    /// Empty, and a Codex that starts asks something below it.
    Asks,
}

/// The first is short, the second reads like Codex's footer, and the others end in a prompt mark, under words or nothing
/// (the fixtures of `inbox::box_surely_empty`).
const DRAFTS: [&str; 4] = ["half a reply", "\n  GPT-5 migration plan\n  Preserve the customer notes.", "Explain this output\n  ❯", "\n  ❯"];

/// The end of a conversation's terminal as `tmux capture-pane -e` gives it. Codex draws its box between two rules, or
/// (older ones, `framed` false) with none.
fn screen(kind: Kind, input: Input, framed: bool) -> String {
    let codex = kind == Kind::Codex;
    let said = if codex { "› an earlier prompt\n\n• Its answer\n" } else { "❯ an earlier prompt\n\n⏺ Its answer\n" };
    let typed = match input {
        Input::Undrawn => return said.into(),
        Input::Draft(which) => DRAFTS[which],
        Input::Asks => return screen(kind, Input::Empty, framed) + "\n\nDo you trust the files in this folder?\nEnter to confirm",
        Input::Empty if codex => "\x1b[2mAsk Codex to do anything\x1b[0m",
        Input::Empty => "",
    };
    let rule = "─".repeat(40);
    match (codex, framed) {
        (true, true) => format!("{said}{rule}\n\x1b[1m›\x1b[0m {typed}\n{rule}\n  ? for shortcuts"),
        (true, false) => format!("{said}\x1b[1m»\x1b[0m {typed}\n\n  \x1b[2mGPT-6.2-Sol xhigh · Main\x1b[0m\n  \x1b[2m← for agents · ? for shortcuts\x1b[0m"),
        _ => format!("{said}{rule}\n❯ {typed}\n{rule}\n  ⏵⏵ bypass permissions on"),
    }
}

/// Two tasks and a conversation in neither, as real records in a home of its own. Panes, transcripts and computer use
/// are stood in for (`Body`); what a terminal shows is read as the app reads it.
struct World {
    cfg: Config,
    bodies: RefCell<HashMap<String, Body>>,
    /// tmux does not answer now: neither its boxes nor its processes can be read.
    dark: Cell<bool>,
    now: u64,
    made: u64,
    dir: TestDir,
}

impl System for World {
    fn questions(&self, session: &str) -> Res<usize> {
        // Sessions here are named `<conversation>.<number>`.
        let body = self.body(session.split('.').next().unwrap());
        if body.unread { Err("no transcript".into()) } else { Ok(body.questions) }
    }
    fn approval(&self, name: &str) -> Option<&'static str> { self.body(name).approval.then_some("a computer-use approval is pending") }
    fn status(&self, record: &Agent) -> Res<Status> {
        if self.dark.get() { return Err("tmux did not answer".into()); }
        Ok(match (self.body(&record.name).live, record.status) {
            (false, _) => Status::Exited,
            // As `Agent::effective_status`: its program is still there.
            (true, Status::Exited) => Status::Running,
            (true, status) => status,
        })
    }
    fn at_rest(&self, record: &Agent) -> Result<(), Stop> {
        if self.blank(record) { Ok(()) } else { Err(Stop::Unclear(format!("{}: the input box has a draft or cannot be read", record.name))) }
    }
    fn blank(&self, record: &Agent) -> bool {
        let body = self.body(&record.name);
        // `b` is the older Codex, `d` the newer.
        body.live && !self.dark.get() && box_rests(record, &screen(record.kind, body.input, record.name != "b"))
    }
}

const STOP: &str = r#"{"session_id":"$","last_assistant_message":"Done."}"#;
const RESUMED: &str = r#"{"session_id":"$","source":"resume"}"#;
/// The end of a turn that does not tell Shifu what the reply said, as Antigravity's and Kimi's.
const WORDLESS: &str = r#"{"session_id":"$"}"#;
/// Every kind that can be resumed by its session, and so be in Past Tasks.
const KINDS: [&str; 9] = ["claude", "codex", "codebuddy", "kimi", "antigravity", "stepfun", "qwen", "opencode", "pi"];

const OTHER_KIND: &str = "only Claude and Codex conversations can go to Past Tasks, so a task with this one in it cannot be moved";

/// Those whose input box Shifu can read, and which it puts to sleep.
const BOXES: [&str; 2] = ["claude", "codex"];

fn stop_of(kind: Kind) -> &'static str { if matches!(kind, Kind::Antigravity | Kind::Kimi) { WORDLESS } else { STOP } }

impl World {
    /// `t-1` holds `a` (Claude) and `b` (Codex), `t-2` holds `c` and `d`, and `e` is in no task. Each has one finished
    /// turn behind it and waits at its input box.
    fn new(tag: &str) -> World { World::of(tag, ["claude", "codex", "claude", "codex", "claude"]) }

    fn of(tag: &str, kinds: [&str; 5]) -> World {
        let dir = TestDir::create(root().join(format!("past-{tag}"))).unwrap();
        for folder in ["agents", "asks", "inbox", "signoffs", "supervision", "snoozes"] { fs::create_dir(dir.path().join(folder)).unwrap(); }
        let cfg = Config { home: dir.path().to_path_buf(), socket: "past-tasks-private".into(), shifu_bin: "/fixture/shifu".into(), user_statusline: None };
        let mut world = World { cfg, bodies: Default::default(), dark: Default::default(), now: 1000, made: 0, dir };
        world.write_tasks(&[("t-1", &["a", "b"]), ("t-2", &["c", "d"])]);
        for (name, kind) in EVERYONE.into_iter().zip(kinds) {
            let record: Agent = serde_json::from_value(json!({
                "name": name, "kind": kind, "command": kind, "cwd": "/fixture/project", "created_at": 1, "status": "starting",
                "status_since": 1, "window_id": "@1", "pane_id": "%1", "session_id": format!("{name}.0"), "last_message": null, "prompted": false
            })).unwrap();
            world.bodies.borrow_mut().insert(name.into(), Body { live: true, ..Default::default() });
            world.save(&record);
            world.hook(name, "SessionStart", r#"{"session_id":"$","source":"startup"}"#);
            world.turn(name);
        }
        world
    }

    fn body(&self, name: &str) -> Body { self.bodies.borrow()[name] }
    fn with(&self, name: &str, change: impl FnOnce(&mut Body)) { change(self.bodies.borrow_mut().get_mut(name).unwrap()); }

    fn write_tasks(&self, tasks: &[(&str, &[&str])]) {
        let tasks: Vec<_> = tasks.iter().map(|(id, agents)| json!({"id": id, "project": "/fixture/project", "name": "Same name", "created_at": 1, "agents": agents})).collect();
        self.write("tasks.json", &json!({"current": "t-1", "tasks": tasks}).to_string());
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.cfg.home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn remove(&self, file: &str) { fs::remove_file(self.dir.path().join(file)).unwrap(); }

    fn load(&self, name: &str) -> Agent { self.load_any(name).unwrap() }
    fn load_any(&self, name: &str) -> Res<Agent> { record(&self.cfg, name) }

    /// Saved with a new revision, as `agent::save` does; any status but Exited ends a sleep.
    fn save(&self, record: &Agent) {
        let asleep = record.asleep && record.status == Status::Exited;
        self.write(&format!("agents/{}.json", record.name), &serde_json::to_string(&Agent { rev: record.rev + 1, asleep, ..record.clone() }).unwrap());
    }

    fn tick(&mut self) -> u64 { self.now += 1; self.now }

    /// An event of conversation `name`'s hooks, `$` its session.
    fn hook(&mut self, name: &str, event: &str, input: &str) {
        let input = parse_input(&input.replace('$', self.load(name).session_id.as_deref().unwrap_or_default()));
        self.told(name, event, &input);
    }

    /// The record first, then the count of its session's turns, as the hook command writes them.
    fn told(&mut self, name: &str, event: &str, input: &HookInput) {
        let now = self.tick();
        let next = apply_event(&self.load(name), event, input, now);
        self.save(&next);
        match event {
            _ if input.from_sub_agent => {}
            "UserPromptSubmit" => inbox::turn_started(&self.cfg.home, &next).unwrap(),
            "Stop" | "StopFailure" | "Interrupt" => inbox::turn_ended(&self.cfg.home, &next).unwrap(),
            _ => {}
        }
    }

    /// The person writes a prompt there.
    fn prompt(&mut self, name: &str) {
        self.with(name, |body| body.input = Input::Empty);
        if self.load(name).kind == Kind::Antigravity { return self.hook(name, "PreInvocation", WORDLESS); }
        self.hook(name, "UserPromptSubmit", r#"{"session_id":"$","prompt":"go on"}"#);
        let mut record = self.load(name);
        record.wait.person += 1;
        self.save(&record);
    }

    fn turn(&mut self, name: &str) { self.prompt(name); self.finish(name); }

    fn finish(&mut self, name: &str) { let kind = self.load(name).kind; self.hook(name, "Stop", stop_of(kind)); }

    /// Its record as the version before left one that reported its own end: without the line it had ended on.
    fn forget_the_line(&self, name: &str) {
        let record = self.load(name);
        self.save(&Agent { waiting_for: None, wait: crate::agent::WaitRecord { slept: None, ..record.wait.ended() }, ..record });
    }

    /// Whether main's rule moves the task (`snapshot` and `past_task_ready` at b135fb1c), on the same stand-ins, but that a
    /// conversation's approval holds no task.
    fn moves_on_main(&self, id: &str) -> bool { self.moves(id, &|_| None) }

    /// The same, where a member that `slept` still has a record for is judged by that one, as while it slept, and must be at
    /// rest in its pane now.
    fn moves(&self, id: &str, slept: &dyn Fn(&str) -> Option<Agent>) -> bool {
        let Ok((_, members)) = task_now(&self.cfg, id) else { return false };
        let home = &self.cfg.home;
        let asks = |path: PathBuf| fs::read(path).ok().and_then(|data| serde_json::from_slice::<crate::bridge::Ask>(&data).ok());
        records(&home.join("asks")).unwrap().into_iter().all(|(_, path)| asks(path).is_some())
            && matches!(crate::sign::given(home, id), Ok((_, false)))
            && members.iter().all(|record| {
                let received = |path: PathBuf| fs::read(path).ok().and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
                    .is_some_and(|message| matches!(message["phase"].as_str(), Some("received" | "cancelled")));
                records(&home.join("inbox").join(&record.name)).unwrap().into_iter().all(|(_, path)| received(path))
                    && match slept(&record.name) {
                        Some(before) => self.ready_on_main(&before, Ok(Status::Exited)) && !self.body(&record.name).unproven && System::status(self, record) == Ok(Status::Idle) && self.at_rest(record).is_ok(),
                        None => self.ready_on_main(record, System::status(self, record)),
                    }
            })
    }

    fn ready_on_main(&self, record: &Agent, status: Res<Status>) -> bool {
        let home = &self.cfg.home;
        if !resumable_later(record) || record.pending_work { return false; }
        if record.approval.is_some() || matches!(record.status, Status::NeedsApproval | Status::Running | Status::Starting) { return false; }
        if !record.asleep && !record.turn_done { return false; }
        if record.wait.current.as_ref().is_some_and(|wait| matches!(wait.kind, WaitKind::Approval | WaitKind::QuestionTool | WaitKind::TurnQuestion)) { return false; }
        if record.kind == Kind::Codex && self.questions(record.session_id.as_deref().unwrap()) != Ok(0) { return false; }
        match crate::supervision::read(home, record) {
            Ok(progress) if !progress.as_ref().is_some_and(|progress| progress.phase == "observing" || progress.phase == "stalled") => {}
            _ => return false,
        }
        if crate::snooze::Snoozes::load(home).of(record, record.status, now_secs()).is_some() { return false; }
        if crate::ask_you::unanswered(home, record).is_some() || inbox::undelivered(home, record) != Ok(0) { return false; }
        if System::approval(self, &record.name).is_some() { return false; }
        match status {
            Ok(Status::Exited) => record.asleep,
            Ok(Status::NeedsReply) => self.at_rest(record).is_ok(),
            _ => false,
        }
    }

    /// Shifu's own sleep (`close_idle`): by the record alone, or after the agent's own SessionEnd.
    fn sleep(&mut self, name: &str, told: bool) {
        let record = self.load(name);
        assert!(record.turn_done && record.status == Status::NeedsReply && !record.pending_work, "`closable` leaves this one awake");
        if told { self.hook(name, "SessionEnd", r#"{"session_id":"$"}"#); }
        self.with(name, |body| { body.live = false; body.input = Input::Empty; });
        let (record, now) = (self.load(name), self.tick());
        if told { self.save(&Agent { asleep: true, ..record }); }
        else { self.save(&Agent { status_since: now, ..crate::app_session::closed(record, true) }); }
    }

    /// It comes back by itself, as one shown when the app opens does: the record first, then its own start.
    fn wake(&mut self, name: &str) { self.start(name); self.hook(name, "SessionStart", RESUMED); }

    fn start(&mut self, name: &str) {
        let record = self.load(name).relaunching(Status::Starting, false);
        self.with(name, |body| body.live = true);
        self.save(&Agent { pane_id: Some("%9".into()), window_id: Some("@9".into()), ..record });
    }

    /// Its wake is not over (`wake::Attempt`): its program has not said yet that it is this conversation, or (`said`) it has,
    /// or it has named `another` since.
    fn attempt(&self, name: &str, said: bool, another: bool) {
        let record = self.load(name);
        self.write(&format!("agents/.wake-{name}"), &json!({"nonce": "1-1-1", "session": record.session_id, "created": record.created_at, "cwd": record.cwd, "kind": record.kind,
            "was_asleep": true, "task": null, "confirmed_pane": record.pane_id.filter(|_| said), "codex_home": null, "owner": null, "conflicting_session": another}).to_string());
        self.with(name, |body| body.unproven = !said || another);
    }

    fn end_attempt(&self, name: &str) { self.remove(&format!("agents/.wake-{name}")); self.with(name, |body| body.unproven = false); }

    /// A Codex that says nothing of its start is found back in its pane (`wake::Wake::look`).
    fn found_back(&mut self, name: &str) {
        let (record, now) = (self.load(name), self.tick());
        self.save(&Agent { status: Status::Idle, status_since: now, ..record });
    }

    /// Its program ended before it was back (`wake::Wake::failed`), or as it said that it was (`begun`).
    fn fail_to_wake(&mut self, name: &str, begun: bool) {
        self.save(&self.load(name).relaunching(Status::Starting, false));
        if begun {
            self.hook(name, "SessionStart", RESUMED);
            self.hook(name, "SessionEnd", r#"{"session_id":"$"}"#);
        }
        let (record, now) = (self.load(name), self.tick());
        self.save(&Agent { status: Status::Exited, status_since: now, asleep: true, ..record });
    }

    /// The tmux server is gone, and every pane and unsent word with it.
    fn lose_panes(&self) {
        for body in self.bodies.borrow_mut().values_mut() { body.live = false; body.input = Input::Empty; }
    }

    /// What `Tmux::forget_lost_panes` then writes, at the next start of any conversation.
    fn forget_lost_panes(&mut self) {
        let now = self.tick();
        for name in EVERYONE {
            let record = self.load(name);
            if record.pane_id.is_some() || record.status != Status::Exited {
                self.save(&Agent { pane_id: None, window_id: None, status: Status::Exited, status_since: now, ..record });
            }
        }
    }

    fn id(&mut self, kind: &str) -> String { self.made += 1; format!("{kind}-{}", self.made) }

    /// `shifu ask`: the question's own file, and its message to the one asked.
    fn ask(&mut self, from: Option<&str>, to: &str) -> String {
        let id = self.id("ask");
        self.write(&format!("asks/{id}.json"), &json!({"id": id, "asker": from, "asker_title": "A", "target": to, "target_title": "B", "question": "Which?", "pid": 1}).to_string());
        self.message(to, &id, "queued");
        id
    }

    /// `shifu ask --you`.
    fn ask_you(&mut self, name: &str) -> String {
        let (id, record) = (self.id("ask-you"), self.load(name));
        self.write(&format!("asks/{id}.json"), &json!({"id": id, "asker": name, "asker_title": "A", "target_title": "you", "question": "Which?", "pid": 1,
            "you": true, "session": record.session_id, "person": record.wait.person, "at": self.now}).to_string());
        id
    }

    /// `shifu ask --you` within a turn, whose reply then ends on the same words, or says nothing.
    fn end_on_a_question(&mut self, name: &str, in_words: bool) -> String {
        let (id, record) = (self.ask_you(name), self.load(name));
        let (home, session) = (self.cfg.home.clone(), record.session_id.as_deref());
        self.change_ask(&id, json!({"turns": inbox::turns_ended(&home, name, session), "started": inbox::turns_started(&home, name, session)}));
        let mut input = parse_input(&if in_words { WHICH } else { WORDLESS }.replace('$', session.unwrap()));
        input.asked_you = (!in_words).then(|| "Which?".to_string());
        self.told(name, "Stop", &input);
        id
    }

    /// The fields of `change` in question `id`'s file.
    fn change_ask(&self, id: &str, change: serde_json::Value) {
        let file = format!("asks/{id}.json");
        let mut ask: serde_json::Value = serde_json::from_slice(&fs::read(self.cfg.home.join(&file)).unwrap()).unwrap();
        for (field, value) in change.as_object().unwrap() { ask[field] = value.clone(); }
        self.write(&file, &ask.to_string());
    }

    /// `shifu ask withdraw` outside a turn, as `ask_you::cmd_withdraw` writes it.
    fn withdraw(&self, name: &str, id: &str) {
        self.write(&format!("asks/{id}.withdrawn"), r#"{"at":1}"#);
        if let Some(settled) = crate::ask_you::asks_nothing(&self.load(name), "Which?") { self.save(&settled); }
    }

    fn message(&self, to: &str, id: &str, phase: &str) {
        let record = self.load(to);
        self.write(&format!("inbox/{to}/{id}.json"), &json!({"id": id, "agent": to, "session_id": record.session_id, "pane": record.pane_id.unwrap_or_default(),
            "cwd": record.cwd, "agent_created_at": 1, "created_at": 1, "text": "private body", "phase": phase}).to_string());
    }

    fn look(&self, id: &str, kept: Option<&str>) -> Res<Check> { check_with(&self.cfg, id, kept, self) }

    /// Moves the task, as the page does: only one with nothing against it.
    fn moved(&self, id: &str) -> String {
        let found = self.look(id, None).unwrap();
        assert!(found.reasons.is_empty() && found.unclear.is_empty(), "{found:?}");
        found.fingerprint
    }

    fn verdict(&self, id: &str, kept: &str) -> Verdict {
        match self.look(id, Some(kept)) {
            Ok(found) if !found.reasons.is_empty() || found.fingerprint != kept => Verdict::Returns,
            Ok(found) if found.unclear.is_empty() => Verdict::Stays,
            _ => Verdict::Shows,
        }
    }
}

/// What the page does with a look at a task it holds in Past Tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    Stays,
    /// Shown, its choice kept: something could not be told.
    Shows,
    /// Shown, and its choice gone.
    Returns,
}

/// What a program that starts again must show is asked of a task that is in Past Tasks as of one that is to go there: that it
/// is this conversation, at an empty box, with nothing asked below it. However its conversation was before.
#[test]
fn a_conversation_that_is_not_surely_back_at_its_box_keeps_no_task_in_past_tasks() {
    for (name, before) in ["a", "b"].into_iter().flat_map(|name| ["asleep", "ended", "woken by the version before"].map(|before| (name, before))) {
        let mut world = World::new("back");
        world.sleep(name, false);
        let kept = world.moved("t-1");
        let record = world.load(name);
        if before == "ended" { world.save(&Agent { asleep: false, ..record }); }
        world.wake(name);
        if before == "woken by the version before" { let record = world.load(name); world.save(&Agent { wait: crate::agent::WaitRecord { slept: None, ..record.wait.clone() }, ..record }); }
        let refused = |world: &World, why: &str| {
            assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "{name}, {before}: {why}");
            assert_eq!(world.look("t-1", Some(&kept)).unwrap().unclear, [format!("{name}: {why}")], "{before}");
            // The same is said of a move, unless its record has no finished turn to go by.
            if before == "asleep" { assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("{name}: {why}")]); }
        };
        let stays = |world: &World| {
            assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{name}, {before}");
            if before == "asleep" { assert_eq!(world.moved("t-1"), kept); }
        };
        const STARTING: &str = "it is still starting: try again in a moment";
        stays(&world);
        world.write(&format!("agents/.wake-{name}"), "{}");
        refused(&world, STARTING);
        for (said, another) in [(false, false), (true, true)] { world.attempt(name, said, another); refused(&world, STARTING); }
        // It said so in another pane than the record names now.
        world.attempt(name, true, false);
        world.save(&Agent { pane_id: Some("%10".into()), ..world.load(name) });
        refused(&world, STARTING);
        // Filing the end of a wake need not change the record, so nobody would look again: what its program said is enough.
        world.attempt(name, true, false);
        stays(&world);
        world.end_attempt(name);
        stays(&world);
        if name == "b" {
            world.with(name, |body| body.input = Input::Asks);
            refused(&world, "the input box has a draft or cannot be read");
            world.with(name, |body| body.input = Input::Empty);
            stays(&world);
        }
    }
}

// Cause 1 of #636.
#[test]
fn questions_between_other_conversations_leave_a_past_task_where_it_is() {
    let mut world = World::new("asks");
    let kept = world.moved("t-1");
    let id = world.ask(Some("c"), "d");
    let own = world.ask_you("e");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "a question in another task");
    for (file, text) in [("reply", "Yes"), ("delivery", "{}"), ("got", ""), ("wait", ""), ("lock", ""), ("withdrawn", "{}")] {
        world.write(&format!("asks/{id}.{file}"), text);
        world.write(&format!("asks/{own}.{file}"), text);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, ".{file} of a question in another task");
    }
    // One asked of a member, by a member, or by a member of the person is this task's; so is the answer to one.
    let to = world.ask(Some("c"), "b");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    world.message("b", &to, "received");
    let kept = world.moved("t-1");
    world.write(&format!("asks/{to}.reply"), "Yes");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    let kept = world.moved("t-1");
    world.ask(Some("a"), "d");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    let kept = world.moved("t-1");
    let you = world.ask_you("a");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    assert!(world.look("t-1", None).unwrap().reasons[0].contains("an answer is pending"));
    // Something else in the answer's place is no answer.
    fs::create_dir(world.cfg.home.join(format!("asks/{you}.reply"))).unwrap();
    assert!(world.look("t-1", None).is_err());
    fs::remove_dir(world.cfg.home.join(format!("asks/{you}.reply"))).unwrap();
    world.write(&format!("asks/{you}.reply"), "Yes");
    world.moved("t-1");
}

// Cause 2 of #636.
#[test]
fn falling_asleep_waking_and_a_lost_pane_leave_a_past_task_where_it_is() {
    // By its record alone, or after the agent's own SessionEnd.
    for told in [false, true] {
        let mut world = World::new(if told { "sleeps-told" } else { "sleeps" });
        let kept = world.moved("t-1");
        for name in ["a", "b", "c"] {
            world.sleep(name, told);
            assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{name} fell asleep");
        }
        for name in ["a", "b", "c"] { world.wake(name); }
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "awake again, given nothing");
        world.lose_panes();
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "the Mac restarted");
        world.forget_lost_panes();
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "their records say so");
        for name in ["a", "b", "c"] { world.wake(name); }
        world.turn("c");
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "a turn in another task");
        world.turn("a");
        assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "a turn in this one");
    }
}

/// A turn that began while no window was open and that a Mac restart then cut off leaves an ended conversation, as a
/// sleep does; the task shows all the same.
#[test]
fn a_turn_that_never_finished_is_not_taken_for_a_sleep() {
    let mut world = World::new("cut-off");
    let kept = world.moved("t-1");
    world.sleep("a", false);
    world.wake("a");
    // Not the person's own prompt: a wakeup, say, which only the turn itself tells of.
    world.hook("a", "UserPromptSubmit", r#"{"session_id":"$","prompt":"m","source":"system"}"#);
    world.lose_panes();
    world.forget_lost_panes();
    assert_eq!(world.load("a").status, Status::Exited);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    assert!(world.look("t-1", None).unwrap().unclear[0].contains("open it again"));
}

// Cause 3 of #636.
#[test]
fn a_state_that_cannot_be_read_shows_the_task_and_keeps_its_choice() {
    let mut world = World::new("unreadable");
    let kept = world.moved("t-1");
    let record = fs::read_to_string(world.cfg.home.join("agents/a.json")).unwrap();
    for (file, bad, good) in [("agents/a.json", "{", Some(record.as_str())), ("asks/ask-9.json", "{", None), ("inbox/a/m.json", "{", None),
        ("inbox/a/m.json", r#"{"phase":"new"}"#, None), ("supervision/a.json", "{", None), ("signoffs/t-1.jsonl", "{", None)] {
        world.write(file, bad);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "{file}");
        assert!(world.look("t-1", None).map_or(true, |found| !found.unclear.is_empty()), "{file}: not moved either");
        match good { Some(good) => world.write(file, good), None => world.remove(file) }
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{file} can be read again");
    }
}

/// A draft typed past Shifu's window is seen only in the box itself, asleep or not when the task was moved. The box is read
/// as strictly as for a move: main's fixtures of a draft that looks like an empty box, in each layout.
#[test]
fn a_draft_in_a_members_box_shows_its_task_and_keeps_its_choice() {
    for (task, name, kind) in [("t-1", "a", Kind::Claude), ("t-1", "b", Kind::Codex), ("t-2", "d", Kind::Codex)] {
        let mut world = World::new("drafts");
        assert_eq!(world.load(name).kind, kind);
        let kept = world.moved(task);
        for woken in [false, true] {
            if woken { world.sleep(name, false); world.wake(name); }
            for which in 0..DRAFTS.len() {
                world.with(name, |body| body.input = Input::Draft(which));
                assert_eq!(world.verdict(task, &kept), Verdict::Shows, "{name}, woken {woken}: {:?}", DRAFTS[which]);
                assert_eq!(world.look(task, Some(&kept)).unwrap().unclear, [format!("{name}: the input box has a draft or cannot be read")]);
                world.with(name, |body| body.input = Input::Empty);
                assert_eq!(world.verdict(task, &kept), Verdict::Stays, "{name}, woken {woken}: cleared");
            }
        }
    }
}

/// An agent that starts has not drawn its box yet: the task shows for as long as that is so, and its choice is never gone.
#[test]
fn a_wake_whose_box_is_not_drawn_yet_does_not_cost_a_past_task_its_choice() {
    for (name, told) in [("a", false), ("a", true), ("b", false), ("b", true)] {
        let mut world = World::new("starting");
        let kept = world.moved("t-1");
        world.sleep(name, told);
        world.with(name, |body| { body.live = true; body.input = Input::Undrawn; });
        world.save(&world.load(name).relaunching(Status::Starting, false));
        assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "{name} starts");
        world.hook(name, "SessionStart", RESUMED);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "{name} loads its conversation");
        world.with(name, |body| body.input = Input::Empty);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{name} is awake, given nothing");
    }
}

/// A tmux that does not answer cannot say what stands in a box, nor a transcript that cannot be read whether it asks.
#[test]
fn a_tmux_or_a_transcript_that_cannot_be_read_shows_a_past_task_and_keeps_its_choice() {
    let mut world = World::new("dark");
    let kept = world.moved("t-1");
    world.dark.set(true);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows);
    assert_eq!(world.look("t-1", None).unwrap().unclear.len(), 2);
    world.dark.set(false);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    world.with("b", |body| body.unread = true);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows);
    world.lose_panes();
    world.forget_lost_panes();
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "ended, it is known no better");
    world.with("b", |body| body.unread = false);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
}

/// Looking at a finished task before it is filed wakes the conversation (#645): it is moved as while it slept, once it is back
/// at an empty box, and refused as before from the first thing that begins in it or comes to it.
#[test]
fn a_sleeping_conversation_that_was_opened_lets_its_task_go_as_while_it_slept() {
    let unfinished = |name: &str| [format!("{name}: the last turn is not confirmed finished")];
    for (name, told) in [("a", false), ("a", true), ("b", false), ("b", true)] {
        let opened = |tag: &str| { let mut world = World::new(tag); world.sleep(name, told); world.moved("t-1"); world.wake(name); world };
        let mut world = World::new("opened");
        world.sleep(name, told);
        let kept = world.moved("t-1");
        world.with(name, |body| body.input = Input::Undrawn);
        world.start(name);
        assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("{name}: it is still starting: try again in a moment")]);
        world.hook(name, "SessionStart", RESUMED);
        assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("{name}: the input box has a draft or cannot be read")]);
        world.with(name, |body| body.input = Input::Empty);
        assert_eq!(world.moved("t-1"), kept, "{name}, told {told}");
        // A compaction begins nothing, and a finished turn is one again.
        world.hook(name, "SessionStart", r#"{"session_id":"$","source":"compact"}"#);
        assert_eq!(world.moved("t-1"), kept);
        world.turn(name);
        world.moved("t-1");
        world.sleep(name, told);
        world.wake(name);
        world.moved("t-1");
        // A Codex may say nothing of its start.
        let mut world = World::new("opened-silently");
        world.sleep(name, told);
        world.start(name);
        world.found_back(name);
        world.moved("t-1");
        for (event, input) in [("UserPromptSubmit", r#"{"session_id":"$","prompt":"m","source":"system"}"#), ("PreToolUse", r#"{"session_id":"$","tool_name":"Bash"}"#),
            ("PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#), ("Stop", r#"{"session_id":"$","agent_id":"sub-1"}"#), ("Notification", r#"{"session_id":"$"}"#),
            ("SessionStart", r#"{"session_id":"a.9","source":"resume"}"#), ("SessionStart", r#"{"session_id":"$","source":"clear"}"#), ("SessionStart", "{}")] {
            let mut world = opened("opened-came");
            world.hook(name, event, input);
            let found = world.look("t-1", None).unwrap();
            assert!(found.reasons.len() + found.unclear.len() == 1, "{name}, told {told}, {event} {input}: {found:?}");
        }
        // It ended without sleeping, and was opened again.
        let mut world = opened("opened-again");
        world.hook(name, "SessionEnd", r#"{"session_id":"$"}"#);
        world.with(name, |body| body.live = false);
        assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("{name}: it ended without going to sleep: open it again and let it finish a turn first")]);
        world.wake(name);
        assert_eq!(world.look("t-1", None).unwrap().unclear, unfinished(name));
        // The version before woke it, and wrote nothing of the sleep.
        let world = opened("opened-before");
        let record = fs::read_to_string(world.cfg.home.join(format!("agents/{name}.json"))).unwrap();
        let mut record: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(record["wait"].as_object_mut().unwrap().remove("slept"), Some(json!("done")));
        world.write(&format!("agents/{name}.json"), &record.to_string());
        assert_eq!(world.look("t-1", None).unwrap().unclear, unfinished(name));
    }
}

/// How a conversation can stop being awake: its record as it is left, by each way out.
fn ways_out() -> [(&'static str, fn(&mut World, &str)); 6] {
    [
        ("awake", |_, _| {}),
        ("put to sleep", |world, name| world.sleep(name, false)),
        ("put to sleep, after its own end", |world, name| world.sleep(name, true)),
        ("ended", |world, name| { world.hook(name, "SessionEnd", r#"{"session_id":"$"}"#); world.with(name, |body| body.live = false); }),
        ("lost its pane", |world, _| world.lose_panes()),
        ("lost its pane, and its record says so", |world, _| { world.lose_panes(); world.forget_lost_panes(); }),
    ]
}

/// A question to the person that has no answer keeps its task in the list, whatever has become of its conversation since.
#[test]
fn an_open_question_is_open_however_its_conversation_ended() {
    for (how, leave) in ways_out() {
        // In words, by a tool its hook told of, and by one that only the transcript shows.
        for (asked, name, ask) in [
            ("in words", "a", (&|w: &mut World| { w.prompt("a"); w.hook("a", "Stop", ASKS); }) as &dyn Fn(&mut World)),
            ("in the place of a finished reply", "a", &|w| w.hook("a", "Stop", ASKS)),
            ("at the end of a long reply", "a", &|w| { w.prompt("a"); w.hook("a", "Stop", &long()); }),
            ("by tool", "a", &|w| { w.prompt("a"); w.hook("a", "PreToolUse", MENU); }),
            ("in the transcript", "b", &|w| w.with("b", |body| body.questions = 1)),
        ] {
            // As Shifu writes the record now, as one from before waits had ids has it, and as the version before left one that
            // reported its own end.
            for (written, opened) in ["now", "with the line alone", "by the version before"].into_iter().flat_map(|written| ["", "opened", "opened after a wake that failed", "opened after one that failed as it began"].map(|opened| (written, opened))) {
                // Only a sleep is woken from: any other end is refused already.
                if !opened.is_empty() && !how.contains("sleep") { continue; }
                let mut world = World::new("asked");
                ask(&mut world);
                let record = world.load(name);
                // One in an open question tool has no finished turn, and is not put to sleep.
                if asked == "by tool" && how.contains("sleep") { continue; }
                if written == "with the line alone" { world.save(&Agent { wait: Default::default(), ..record }); }
                leave(&mut world, name);
                if written == "by the version before" && how.contains("its own end") {
                    world.forget_the_line(name);
                }
                if opened.contains("failed") { world.fail_to_wake(name, opened.contains("began")); }
                if !opened.is_empty() { world.wake(name); }
                // That record has only the start of the reply: nothing in it says that it asked, as on main.
                if written == "by the version before" && how.contains("its own end") && asked == "at the end of a long reply" { assert!(world.look("t-1", None).unwrap().reasons.is_empty()); continue; }
                let found = world.look("t-1", None).unwrap();
                assert!(!found.reasons.is_empty() || !found.unclear.is_empty(), "{asked}, written {written}, {how} {opened}: {found:?}");
                // While the record still has the question, that is the reason given, not a doubt.
                if name == "a" && (how.contains("sleep") || world.load("a").waiting_for.is_some_and(|line| line.ends_with('?'))) && asked != "by tool" {
                    assert_eq!(found.reasons, ["a: an answer or approval is pending"], "{asked}, written {written}, {how} {opened}");
                }
            }
        }
        // One that turns up in the transcript of a member of a past task.
        let mut world = World::new("asked-kept");
        let kept = world.moved("t-1");
        leave(&mut world, "b");
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{how}");
        world.with("b", |body| body.questions = 1);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "{how}");
    }
}

/// Every finished task that main lets the person move can be moved, whoever wrote its records: one of Claude and Codex
/// conversations. Shifu cannot read the input box of any other kind of agent, so their tasks are refused, as on main, and
/// told so whatever such a conversation does (#645).
#[test]
fn a_finished_claude_or_codex_conversation_can_be_moved_and_any_other_is_refused_as_on_main() {
    for kind in KINDS {
        for old in [false, true] {
            let mut world = World::of("kinds", [kind, "codex", "claude", "codex", "claude"]);
            let record = world.load("a");
            if old { world.save(&Agent { wait: Default::default(), ..record }); }
            if !BOXES.contains(&kind) {
                assert!(!world.moves_on_main("t-1"));
                for then in ["at its box", "at work", "ended", "opened again"] {
                    match then {
                        "at work" => world.prompt("a"),
                        "ended" => { world.finish("a"); world.hook("a", "SessionEnd", r#"{"session_id":"$"}"#); world.with("a", |body| body.live = false); }
                        "opened again" => world.wake("a"),
                        _ => {}
                    }
                    let found = world.look("t-1", None).unwrap();
                    assert_eq!((found.reasons.len(), found.unclear), (0, vec![format!("a: {OTHER_KIND}")]), "{kind}, {then}");
                }
                continue;
            }
            assert!(world.moves_on_main("t-1"));
            let kept = world.moved("t-1");
            world.lose_panes();
            world.forget_lost_panes();
            assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{kind}");
            // Also where what its record has of a reply ends on a question, and the reply does not, or an answered one does.
            let quotes = format!(r#"{{"session_id":"$","last_assistant_message":"{}Yes."}}"#, "Is it done?\\n".repeat(25));
            for (told, asked_before, end) in [(false, false, STOP), (true, false, STOP), (true, false, quotes.as_str()), (true, true, WORDLESS)] {
                let mut world = World::of("kinds-asleep", [kind, "codex", "claude", "codex", "claude"]);
                if asked_before { world.prompt("a"); world.hook("a", "Stop", ASKS); }
                world.prompt("a");
                world.hook("a", "Stop", end);
                let record = world.load("a");
                if old { world.save(&Agent { wait: Default::default(), ..record }); }
                world.sleep("a", told);
                assert!(world.moves_on_main("t-1"));
                world.moved("t-1");
            }
        }
    }
}

/// As on main, and with what to do about it.
#[test]
fn a_conversation_that_ended_without_sleeping_is_refused_until_it_has_finished_a_turn_again() {
    let mut world = World::new("ended");
    let ended = "it ended without going to sleep: open it again and let it finish a turn first";
    world.lose_panes();
    assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("a: {ended}"), format!("b: {ended}")]);
    world.forget_lost_panes();
    assert_eq!(world.look("t-1", None).unwrap().unclear, [format!("a: {ended}"), format!("b: {ended}")]);
    for name in ["a", "b"] { world.wake(name); }
    assert_eq!(world.look("t-1", None).unwrap().unclear, ["a: the last turn is not confirmed finished", "b: the last turn is not confirmed finished"]);
    for name in ["a", "b"] { world.turn(name); }
    world.moved("t-1");
}

/// A question the conversation took back is open no more, though the end of its reply still says it: neither awake nor
/// once it is asleep, however it fell asleep (the third review of #639).
#[test]
fn a_question_taken_back_does_not_bring_its_task_back_when_its_conversation_falls_asleep() {
    for (told, in_words) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut world = World::new("taken-back");
        world.prompt("a");
        let id = world.end_on_a_question("a", in_words);
        assert!(world.look("t-1", None).unwrap().reasons[0].contains("an answer"));
        world.withdraw("a", &id);
        let kept = world.moved("t-1");
        world.sleep("a", told);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "told {told}, in words {in_words}");
        assert_eq!(world.moved("t-1"), kept);
        assert!(world.moves_on_main("t-1"));
        // Nor with what is told of it afterwards, or with a wake that fails before the conversation is back.
        for (event, input) in [("SessionEnd", r#"{"session_id":"$"}"#), ("PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#)] {
            world.hook("a", event, input);
            assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{event} later, told {told}, in words {in_words}");
        }
        for begun in [false, true] {
            world.fail_to_wake("a", begun);
            assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "a failed wake, begun {begun}, told {told}, in words {in_words}");
        }
        let asleep = world.load("a");
        world.wake("a");
        assert_eq!(world.moved("t-1"), kept, "opened, told {told}, in words {in_words}");
        world.save(&asleep);
        world.with("a", |body| body.live = false);
        // One that fell asleep under the version before has only its reply to go by, which says it still, and the question's
        // own file, which says that it was taken back (the fourth review of #639).
        world.forget_the_line("a");
        assert!(world.moves_on_main("t-1"));
        assert_eq!(world.moved("t-1"), kept, "an older record, told {told}, in words {in_words}");
        world.wake("a");
        assert_eq!(world.moved("t-1"), kept, "an older record, opened, told {told}, in words {in_words}");
    }
}

/// What the reply of an older sleeper asks is settled only by the question that surely is the one it repeats.
#[test]
fn only_the_question_of_the_same_turn_settles_what_the_reply_of_an_older_sleeper_asks() {
    let asleep = |tag: &str, end: Option<&str>, change: serde_json::Value| {
        let mut world = World::new(tag);
        world.save(&Agent { created_at: 900, ..world.load("a") });
        world.prompt("a");
        let id = world.end_on_a_question("a", true);
        if let Some(end) = end { world.write(&format!("asks/{id}.{end}"), "Yes"); }
        world.change_ask(&id, change);
        world.sleep("a", true);
        world.forget_the_line("a");
        assert_eq!(world.moves_on_main("t-1"), end.is_some(), "{tag}");
        world
    };
    let still = ["a: an answer or approval is pending".to_string()];
    for end in ["withdrawn", "reply"] {
        for question in ["Which?", "Two ways to do it.\n\n**Which?**"] { asleep("settled", Some(end), json!({"question": question})).moved("t-1"); }
        for doubt in [json!({"question": "Which one?"}), json!({"asker": "c"}), json!({"at": 899}), json!({"at": 0}), json!({"you": false}), json!({"id": "ask-you-0"}),
            json!({"session": "a.1"}), json!({"session": null}), json!({"turns": 0}), json!({"turns": null}), json!({"started": 1}), json!({"started": null})] {
            assert_eq!(asleep("doubt", Some(end), doubt.clone()).look("t-1", None).unwrap().reasons, still, "{end}, {doubt}");
        }
        // The same words again, in a turn the person began or one it began by itself.
        for prompted in [true, false] {
            let mut world = asleep("again", Some(end), json!({}));
            world.wake("a");
            if prompted { world.prompt("a"); }
            world.hook("a", "Stop", WHICH);
            world.sleep("a", true);
            world.forget_the_line("a");
            assert_eq!(world.look("t-1", None).unwrap().reasons, still, "{end}, prompted {prompted}");
        }
        // The turns cannot be counted.
        let world = asleep("uncounted", Some(end), json!({}));
        world.write("inbox/a/.stopped", "{");
        assert_eq!(world.look("t-1", None).unwrap().reasons, still);
    }
    assert_eq!(asleep("open", None, json!({})).look("t-1", None).unwrap().reasons, still);
    // Asked twice in that turn, and only one of the two taken back.
    let mut world = asleep("twice", Some("withdrawn"), json!({}));
    world.ask_you("a");
    assert_eq!(world.look("t-1", None).unwrap().reasons, ["a: an answer is pending"]);
}

/// Names are used again: what an earlier conversation of the same name asked, or was asked, is not this one's.
#[test]
fn a_question_from_before_a_member_was_made_is_not_its_own() {
    let mut world = World::new("name-again");
    let made = Agent { created_at: 500, ..world.load("a") };
    world.save(&made);
    let ask = |world: &World, id: &str, at: u64| world.write(&format!("asks/{id}.json"),
        &json!({"id": id, "asker": "a", "asker_title": "A", "target": "c", "target_title": "C", "question": "Which?", "pid": 1, "at": at}).to_string());
    ask(&world, "ask-1", 499);
    let kept = world.moved("t-1");
    world.write("asks/ask-1.reply", "Yes");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "a late answer to the one before");
    ask(&world, "ask-2", 500);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "its own");
    // One from before questions had a time may be its own.
    let kept = world.moved("t-1");
    ask(&world, "ask-3", 0);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    world.tick();
}

#[test]
fn every_unresolved_delivery_phase_protects_the_task_and_a_receipt_written_again_does_not_bring_it_back() {
    let mut world = World::new("inbox");
    for phase in ["queued", "delivering", "written", "unknown"] {
        world.message("a", "m", phase);
        assert!(world.look("t-1", None).unwrap().reasons[0].contains("a: messages"), "{phase}");
    }
    world.message("a", "m", "received");
    let kept = world.moved("t-1");
    // A wake moves the receipt to its new pane.
    world.sleep("a", false);
    world.wake("a");
    world.message("a", "m", "cancelled");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    let before = fs::read(world.cfg.home.join("inbox/a/m.json")).unwrap();
    world.message("d", "m2", "queued");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "a message in another task");
    world.message("a", "m2", "received");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "a message to a member, even one it has already read");
    assert_eq!(fs::read(world.cfg.home.join("inbox/a/m.json")).unwrap(), before, "a look writes nothing");
}

#[test]
fn a_member_that_waits_for_the_person_in_any_way_brings_its_task_back() {
    let member = "/fixture/project";
    for (what, change) in [
        ("an approval", (&|w: &mut World| w.hook("a", "PermissionRequest", r#"{"session_id":"$","tool_name":"Bash","tool_input":{"command":"git push"}}"#)) as &dyn Fn(&mut World)),
        ("a question seen in the transcript", &|w| w.with("b", |body| body.questions = 1)),
        ("a computer-use approval", &|w| w.with("a", |body| body.approval = true)),
        ("a sign-off", &|w| w.write("signoffs/t-1.jsonl", "{\"task_id\":\"t-1\",\"by\":\"a\",\"verdict\":\"approved\",\"at\":1,\"task\":\"Task\",\"checked\":\"Checked rows\",\"commit\":null}\n")),
        ("a reminder", &|w| {
            let wait = w.load("a").wait.current.unwrap().id;
            w.write(&format!("snoozes/{wait}.json"), &json!({"agent": "a", "wait_id": wait, "until": now_secs() + 3600, "at": now_secs()}).to_string());
        }),
        ("an observation", &|w| {
            let session = w.load("a").session_id;
            w.write("supervision/a.json", &json!({"run_id": "r", "agent": "a", "session_id": session, "cwd": member, "deadline": "", "batch": null,
                "completed": 1, "target": 2, "last_progress_at": 1, "phase": "observing", "error": null}).to_string());
        }),
        ("another conversation in its pane", &|w| w.hook("a", "SessionStart", r#"{"session_id":"a.9","source":"clear"}"#)),
        ("a member less", &|w| w.write_tasks(&[("t-1", &["a"]), ("t-2", &["c", "d"])])),
        ("a member more", &|w| w.write_tasks(&[("t-1", &["a", "b", "e"]), ("t-2", &["c", "d"])])),
    ] {
        let mut world = World::new("needs");
        let kept = world.moved("t-1");
        change(&mut world);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "{what}");
        assert_ne!(world.look("t-2", None).unwrap().fingerprint, kept);
        world.moved("t-2");
    }
    // Its order, name and mode are how it is shown, not who is in it. A member another task claims too is a doubt.
    let world = World::new("needs-shown");
    let kept = world.moved("t-1");
    world.write("tasks.json", &json!({"current": "t-2", "tasks": [{"id": "t-1", "project": member, "name": "Another name", "created_at": 1, "agents": ["b", "a"], "mode": "team"}]}).to_string());
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    world.write_tasks(&[("t-1", &["a", "b"]), ("t-2", &["b"])]);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows);
}

#[test]
fn a_conversations_approval_holds_no_task_and_a_later_one_brings_it_back() {
    let world = World::new("signoffs");
    let sign = |given: &[(Option<&str>, &str)]| world.write("signoffs/t-1.jsonl", &signoffs(given));
    let unsigned = world.moved("t-1");
    let (approved, own) = ((Some("a"), "approved"), (None, "approved"));
    sign(&[approved]);
    assert_eq!(world.verdict("t-1", &unsigned), Verdict::Returns, "the first since it was moved");
    let kept = world.moved("t-1");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    // The person's own approval asks nothing of them; the same words of the same conversation once more are news.
    sign(&[approved, own]);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    sign(&[approved, approved]);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Returns);
    // Without a conversation's sign-off the mark is the one earlier versions gave.
    sign(&[own]);
    assert_eq!(world.verdict("t-1", &unsigned), Verdict::Stays);
    for who in [Some("a"), None] {
        sign(&[approved, (who, "changes")]);
        assert_eq!(world.look("t-1", None).unwrap().reasons, ["Changes requested at sign-off"], "{who:?}");
        assert_eq!(world.verdict("t-1", &kept), Verdict::Returns, "{who:?}");
        sign(&[approved, (who, "changes"), approved]);
        world.moved("t-1");
    }
}

/// Task `t-1`'s history of sign-offs: by whom (the person: none) and with what verdict.
fn signoffs(given: &[(Option<&str>, &str)]) -> String {
    given.iter().map(|(by, verdict)| format!("{}\n", json!({"task_id": "t-1", "by": by, "verdict": verdict, "at": 1, "task": "Task", "checked": "Checked rows", "commit": null}))).collect()
}

#[test]
fn links_are_never_followed_and_never_read_as_nothing_there() {
    use std::os::unix::fs::symlink;
    let world = World::new("links");
    let home = &world.cfg.home;
    symlink(home.join("agents/a.json"), home.join("asks/ask-1.json")).unwrap();
    assert!(world.look("t-1", None).is_err());
    world.remove("asks/ask-1.json");
    fs::remove_dir(home.join("asks")).unwrap();
    symlink(home.join("agents"), home.join("asks")).unwrap();
    assert!(world.look("t-1", None).is_err());
    world.remove("asks");
    world.moved("t-1");
    // Nor is a link that leads nowhere no observation, no sign-off or no word on an answer.
    fs::create_dir(home.join("asks")).unwrap();
    let kept = world.moved("t-1");
    world.write("asks/ask-2.json", &json!({"id": "ask-2", "asker": "c", "asker_title": "C", "target_title": "you", "question": "Which?", "pid": 1, "you": true}).to_string());
    world.write("asks/ask-2.reply", "Yes");
    for file in ["supervision/a.json", "signoffs/t-1.jsonl", "asks/ask-2.delivery"] {
        symlink(home.join("nowhere"), home.join(file)).unwrap();
        assert!(world.look("t-1", None).is_err(), "{file}");
        assert_eq!(world.verdict("t-1", &kept), Verdict::Shows, "{file}");
        world.remove(file);
        assert_eq!(world.verdict("t-1", &kept), Verdict::Stays, "{file}");
    }
}

/// Checks go one after another: one that waited on a pipe would hold up every past task.
#[test]
fn a_pipe_in_the_place_of_a_record_holds_nothing_up() {
    for file in ["asks/ask-2.delivery", "asks/ask-2.reply", "supervision/a.json", "signoffs/t-1.jsonl", "inbox/a/m.json", "agents/a.json"] {
        let world = World::new(&format!("pipe-{}", file.replace('/', "-")));
        world.write("asks/ask-2.json", &json!({"id": "ask-2", "asker": "a", "asker_title": "A", "target_title": "you", "question": "Which?", "pid": 1, "you": true}).to_string());
        world.write("asks/ask-2.reply", "Yes");
        let path = world.cfg.home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&path);
        let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (told, tell) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = told.send(world.look("t-1", None).is_err()); });
        assert_eq!(tell.recv_timeout(std::time::Duration::from_secs(20)), Ok(true), "{file}");
    }
}

/// A saved mark is compared by later versions too.
#[test]
fn a_mark_is_the_same_in_every_version() {
    let of = |fields: &[&str]| { let mut mark = Mark(0xcbf2_9ce4_8422_2325); for field in fields { mark.add(field); } format!("{:016x}", mark.0) };
    assert_eq!(of(&["t-1", "/work"]), "c476083ed453e113");
    assert_ne!(of(&["ab", "c"]), of(&["a", "bc"]));
}

/// `World`, where something happens while the check is at its members.
struct Meanwhile<'a>(&'a World, &'a dyn Fn(&World));

impl System for Meanwhile<'_> {
    fn questions(&self, session: &str) -> Res<usize> { self.0.questions(session) }
    fn approval(&self, name: &str) -> Option<&'static str> { (self.1)(self.0); self.0.approval(name) }
    fn status(&self, record: &Agent) -> Res<Status> { self.0.status(record) }
    fn at_rest(&self, record: &Agent) -> Result<(), Stop> { self.0.at_rest(record) }
    fn blank(&self, record: &Agent) -> bool { self.0.blank(record) }
}

#[test]
fn what_comes_while_a_task_is_looked_at_counts_against_it() {
    let world = World::new("meanwhile");
    let kept = world.moved("t-1");
    let sign = |w: &World| w.write("signoffs/t-1.jsonl", "{\"task_id\":\"t-1\",\"by\":\"a\",\"verdict\":\"approved\",\"at\":1,\"task\":\"Task\",\"checked\":\"Checked rows\",\"commit\":null}\n");
    assert_eq!(check_with(&world.cfg, "t-1", None, &Meanwhile(&world, &sign)).unwrap_err(), "Task changed during the check");
    world.remove("signoffs/t-1.jsonl");
    assert_eq!(check_with(&world.cfg, "t-1", Some(&kept), &Meanwhile(&world, &sign)).unwrap().reasons, ["Something came to this task since it was moved"]);
    let changes = |w: &World| w.write("signoffs/t-1.jsonl", &signoffs(&[(None, "changes")]));
    for kept in [None, Some(kept.as_str())] {
        world.remove("signoffs/t-1.jsonl");
        assert_eq!(check_with(&world.cfg, "t-1", kept, &Meanwhile(&world, &changes)).unwrap().reasons, ["Changes requested at sign-off"]);
    }
    world.remove("signoffs/t-1.jsonl");
    // Neither of these is in the mark: an observation that starts, and a late word of a sub-agent.
    let observe = |w: &World| w.write("supervision/a.json", &json!({"run_id": "r", "agent": "a", "session_id": "a.0", "cwd": "/fixture/project", "deadline": "", "batch": null,
        "completed": 1, "target": 2, "last_progress_at": 1, "phase": "observing", "error": null}).to_string());
    let reopen = |w: &World| { let record = w.load("a"); w.save(&Agent { turn_done: false, ..record }); };
    for kept in [None, Some(kept.as_str())] {
        assert_eq!(check_with(&world.cfg, "t-1", kept, &Meanwhile(&world, &observe)).unwrap().reasons, ["a: an active observation is pending"]);
        world.remove("supervision/a.json");
    }
    let before = world.load("a");
    assert_eq!(check_with(&world.cfg, "t-1", Some(&kept), &Meanwhile(&world, &reopen)).unwrap().reasons, ["a: the last turn is not confirmed finished"]);
    world.save(&before);
    // A record that changes at all is not moved as it was looked at, as on main; one that starts again by itself stays.
    let mut slept = World::new("meanwhile-asleep");
    slept.sleep("b", false);
    let again = |w: &World| w.save(&w.load("b").relaunching(Status::Starting, false));
    assert!(check_with(&slept.cfg, "t-1", None, &Meanwhile(&slept, &again)).unwrap_err().contains("changed during the check"));
    let asleep = Agent { status: Status::Exited, asleep: true, ..slept.load("b") };
    slept.save(&asleep);
    let kept_asleep = slept.moved("t-1");
    let found = check_with(&slept.cfg, "t-1", Some(&kept_asleep), &Meanwhile(&slept, &again)).unwrap();
    assert!(found.reasons.is_empty() && found.unclear.is_empty(), "{found:?}");
    let message = |w: &World| w.message("a", "m", "received");
    assert!(check_with(&world.cfg, "t-1", None, &Meanwhile(&world, &message)).unwrap_err().contains("changed during the check"));
    world.remove("inbox/a/m.json");
    assert_eq!(check_with(&world.cfg, "t-1", Some(&kept), &Meanwhile(&world, &message)).unwrap().reasons.len(), 1);
}

/// SplitMix64: the same walk on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % end as u64) as usize
    }
    fn of<'a, T: ?Sized>(&mut self, items: &[&'a T]) -> &'a T { items[self.below(items.len())] }
}

/// What a conversation asked its person, by the only way Shifu can hear of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Asked {
    /// The last line of its reply.
    InWords,
    /// A question tool that its hook told of.
    ByTool,
    /// A question tool that only its transcript shows.
    InTranscript,
}

/// What the walk knows of a conversation from what it did to it, never from its record: what its person was asked there
/// and has not answered, and whether its last turn is over.
#[derive(Clone, Default)]
struct Truth {
    asked: BTreeSet<Asked>,
    /// Its own `shifu ask --you`, not answered.
    question: Option<String>,
    /// Its last turn is not over, was cut off, or left work behind.
    open: bool,
    /// Its record has not got the end of its last reply: a long one, or one without words.
    long: bool,
    /// Its last reply ended on the words of its own `shifu ask --you`, which it may have taken back since.
    quoted: bool,
    /// Its last reply asks in those same words, and none of its `--you` questions asked it.
    repeats: bool,
    /// It fell asleep on a question in words under the version before, which kept no trace of it but the reply's start.
    lost_the_line: bool,
    /// It fell asleep under the version before, which left the reply and not the line it ended on.
    reread: bool,
    /// Its record is one an older Shifu wrote.
    old: bool,
    /// It came back by itself, or to a session of before, and was given nothing since.
    woken: bool,
    /// It came back from a sleep, and nothing has begun in it or come to it since: its record as it slept.
    slept: Option<Agent>,
    /// A wake failed since it fell asleep, as it began or before.
    failed: bool,
    /// It ended after it came back from a sleep, given nothing in between.
    ended_woken: bool,
    /// Its messages that have not reached it.
    messages: Vec<String>,
    /// How it is: awake, woken from a sleep, asleep, ended, or lost with its pane.
    how: &'static str,
}

impl Truth {
    /// It ended without going to sleep.
    fn end(&mut self, how: &'static str) {
        self.ended_woken |= self.slept.take().is_some();
        self.how = how;
    }
}

/// A task in Past Tasks as the walk knows it.
#[derive(Clone)]
struct Past {
    /// The mark and the members it was moved with.
    mark: String,
    members: BTreeSet<&'static str>,
    /// Those to whom something has come since, whichever task they were in then.
    came: BTreeSet<String>,
    /// One of its conversations has signed since.
    signed: bool,
}

/// One walk's state beside its `World`.
struct Walk {
    world: World,
    truth: HashMap<&'static str, Truth>,
    /// The other session of each: its number, how it was left, and what its transcript asks.
    elsewhere: HashMap<&'static str, (usize, Truth, usize)>,
    tasks: BTreeMap<&'static str, Vec<&'static str>>,
    past: HashMap<&'static str, Past>,
    asks: Vec<(String, Vec<&'static str>)>,
    /// Those that once ended a turn on their own `--you` question, answered or taken back since.
    closed: BTreeSet<&'static str>,
    /// Those that have slept.
    slept: BTreeSet<&'static str>,
    /// Records that cannot be read now, and what to do to them so that they can: the file, its text, whose it is.
    damage: Option<(String, Option<String>, Option<&'static str>)>,
    /// `t-1`'s sign-offs: by whom, and with what verdict.
    signoffs: Vec<(Option<&'static str>, &'static str)>,
    reached: BTreeMap<String, usize>,
    /// Each way the rule was broken: how often, and the first time.
    wrong: BTreeMap<String, (usize, String)>,
}

const EVERYONE: [&str; 5] = ["a", "b", "c", "d", "e"];
const ASKS: &str = r#"{"session_id":"$","last_assistant_message":"Shall I merge?"}"#;
/// The same question, past what a record keeps of a reply.
fn long() -> String { format!(r#"{{"session_id":"$","last_assistant_message":"{}\n\nShall I merge?"}}"#, "What I did. ".repeat(40)) }
/// The words of `World::ask_you`'s question.
const WHICH: &str = r#"{"session_id":"$","last_assistant_message":"Which?"}"#;
const MENU: &str = r#"{"session_id":"$","tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Which one?"}]}}"#;

impl Walk {
    fn new(kinds: [&str; 5], reached: BTreeMap<String, usize>, wrong: BTreeMap<String, (usize, String)>) -> Walk {
        Walk {
            world: World::of("walk", kinds), truth: EVERYONE.iter().map(|name| (*name, Truth { how: "awake", ..Default::default() })).collect(),
            elsewhere: EVERYONE.iter().map(|name| (*name, (1, Truth::default(), 0))).collect(),
            tasks: [("t-1", vec!["a", "b"]), ("t-2", vec!["c", "d"])].into(), past: HashMap::new(), asks: vec![], closed: BTreeSet::new(), slept: BTreeSet::new(), damage: None, signoffs: vec![], reached, wrong,
        }
    }

    fn note(&mut self, what: &str) { *self.reached.entry(what.to_string()).or_default() += 1; }

    fn wrong(&mut self, what: String, first: impl FnOnce() -> String) { self.wrong.entry(what).or_insert_with(|| (0, first())).0 += 1; }

    fn task_of(&self, name: &str) -> Option<&'static str> { self.tasks.iter().find(|(_, members)| members.contains(&name)).map(|(id, _)| *id) }

    /// Something happened to this conversation that its task is to come back for.
    fn cause(&mut self, name: &str) {
        for past in self.past.values_mut() { past.came.insert(name.into()); }
    }

    /// Something has come to this task since it was moved, or other people are in it now. One who joined and left again while
    /// the task showed for another reason has changed nothing.
    fn caused(&self, id: &str) -> bool {
        let (past, members) = (&self.past[id], &self.tasks[id]);
        past.signed || members.iter().any(|name| past.came.contains(*name)) || members.iter().copied().collect::<BTreeSet<_>>() != past.members
    }

    fn truth(&mut self, name: &str) -> &mut Truth { self.truth.get_mut(name).unwrap() }

    /// Its `--you` question was answered or taken back. Where only the reply that repeats it is left, that says so.
    fn settle(&mut self, name: &'static str) {
        let truth = self.truth(name);
        if !truth.quoted || truth.question.is_some() { return; }
        if truth.reread { truth.asked.remove(&Asked::InWords); }
        self.closed.insert(name);
    }

    /// Whether anything about this task cannot be told now.
    fn doubt(&self, id: &str) -> bool {
        self.damage.as_ref().is_some_and(|(_, _, whose)| whose.is_none_or(|name| self.task_of(name) == Some(id)))
            || self.tasks[id].iter().any(|name| { let body = self.world.body(name); body.input != Input::Empty || body.unread || body.unproven })
    }

    /// The person was asked something here and has not answered, as far as anything Shifu ever kept can say.
    fn asks(&self, name: &str) -> bool {
        let truth = &self.truth[name];
        truth.question.is_some() || truth.asked.iter().any(|asked| !(*asked == Asked::InWords && truth.lost_the_line))
    }

    /// Which tasks may be moved, whether they are in Past Tasks or not: main's rule, less those with a question open, and one
    /// that woke and was given nothing goes as it slept.
    fn compare(&mut self, step: &str) {
        for id in ["t-1", "t-2"] {
            let on_main = self.world.moves(id, &|name| self.truth[name].slept.clone());
            let asks = self.tasks[id].iter().any(|name| self.asks(name));
            let found = self.world.look(id, None);
            let here = found.as_ref().is_ok_and(|found| found.reasons.is_empty() && found.unclear.is_empty());
            let left = self.left(id);
            if here && id == "t-1" && self.signoffs.last() == Some(&(Some("a"), "approved")) { self.note("may move: awaits the person's sign-off"); }
            if here != (on_main && !asks) {
                self.wrong(format!("on main {on_main}, here {here}, with {left:?}"), || format!("{step}: {id}: {found:?}"));
            }
            for name in self.tasks[id].clone() {
                let (kind, truth) = (self.world.load_any(name).map_or("", |record| record.kind.as_str()), self.truth[name].clone());
                let old = if truth.old { ", an older record" } else { "" };
                if here { self.note(&format!("may move: {kind} {}{old}", truth.how)); }
                if here && truth.quoted { self.note(&format!("may move: its question taken back, {}{old}", truth.how)); }
                if here && truth.failed { self.note(&format!("may move: a wake of it failed, {}{old}", truth.how)); }
                let unfinished = found.as_ref().is_ok_and(|found| found.unclear.contains(&format!("{name}: the last turn is not confirmed finished")));
                if unfinished && truth.ended_woken && truth.how == "awake" && self.finished_one(name) { self.note("not moved: ended after it was woken, and opened again"); }
                if unfinished && truth.old && truth.how == "woken" && self.finished_one(name) { self.note("not moved: woken by the version before"); }
                if truth.repeats && truth.reread && truth.how == "asleep" && self.closed.contains(name) && !here { self.note("not moved: asks again as before, asleep, an older record"); }
                if found.as_ref().is_ok_and(|found| found.unclear.contains(&format!("{name}: {OTHER_KIND}"))) { self.note(&format!("never moved: {kind}")); }
            }
            if let (true, false, [one]) = (on_main, here, &left[..]) { self.note(&format!("only main moves: {one}")); }
        }
    }

    fn finished_one(&self, name: &str) -> bool {
        let truth = &self.truth[name];
        truth.asked.is_empty() && truth.question.is_none() && !truth.open && truth.messages.is_empty() && !self.world.body(name).approval
    }

    /// Nothing in this task is unfinished, going by what happened in it.
    fn finished(&self, id: &str) -> bool {
        self.tasks[id].iter().all(|name| self.finished_one(name)) && !(id == "t-1" && self.signoffs.last().is_some_and(|(_, verdict)| *verdict == "changes"))
    }

    /// What each member still wants of the person, or cannot say, and how that member is.
    fn left(&self, id: &str) -> Vec<String> {
        self.tasks[id].iter().filter_map(|name| {
            let truth = &self.truth[name];
            let mut what: Vec<String> = truth.asked.iter().map(|asked| format!("{asked:?}")).collect();
            for (left, said) in [(truth.question.is_some(), "asked-you"), (truth.open, "open"), (!truth.messages.is_empty(), "messages"),
                (self.world.body(name).approval, "approval")] { if left { what.push(said.into()); } }
            (!what.is_empty()).then(|| format!("{} {}", what.join("+"), truth.how))
        }).collect()
    }

    /// The rule, both ways, for every task in Past Tasks.
    fn check(&mut self, step: &str) {
        self.compare(step);
        for id in ["t-1", "t-2"] {
            let Some(Past { mark, .. }) = self.past.get(id).cloned() else { continue };
            let cause = self.caused(id);
            let verdict = self.world.verdict(id, &mark);
            // What waits for the person counts for as long as it does; what came to the task counts for good.
            let expected: &[Verdict] = match (cause || !self.finished(id), self.doubt(id)) {
                (false, false) => &[Verdict::Stays],
                (false, true) => &[Verdict::Shows],
                (true, false) => &[Verdict::Returns],
                // It shows either way; its choice goes once what cannot be read now can be.
                (true, true) => &[Verdict::Shows, Verdict::Returns],
            };
            let left = self.left(id);
            if !expected.contains(&verdict) {
                let found = format!("{step}: {id} {verdict:?}, not {expected:?}: {:?}", self.world.look(id, Some(&mark)));
                self.wrong(format!("{verdict:?} with {left:?}"), || found);
            }
            self.note(&format!("{verdict:?} after {}", step.split(' ').next().unwrap()));
            if !cause { for one in left { self.note(&format!("in Past Tasks: {one}")); } }
            if verdict == Verdict::Returns || !expected.contains(&verdict) { self.past.remove(id); }
        }
    }

    /// The person moves the task. `compare` says of every state whether that goes through as it should.
    fn try_move(&mut self, id: &'static str) {
        match self.world.look(id, None) {
            Ok(found) if found.reasons.is_empty() && found.unclear.is_empty() => {
                let awake = self.tasks[id].iter().filter(|name| self.world.body(name).live).count();
                self.note(if awake == 0 { "moved asleep" } else { "moved awake" });
                // A question no record of the version before can show is gone for Shifu, as on main.
                for name in self.tasks[id].clone() { if self.truth[name].lost_the_line { self.truth(name).asked.remove(&Asked::InWords); } }
                self.past.insert(id, Past { mark: found.fingerprint, members: self.tasks[id].iter().copied().collect(), came: BTreeSet::new(), signed: false });
            }
            _ => {
                self.note("move refused");
                if let [one] = &self.left(id)[..] { self.note(&format!("refused: {one}")); }
            }
        }
    }

    fn step(&mut self, random: &mut Random) -> String {
        // By chance alone the walk hardly ever gets to five things: a question that ended a reply is taken back or
        // answered and its conversation then put to sleep; or it asks the same in words after that, and then sleeps; one that sleeps on
        // such a question, or on a long one, is woken, or after a wake that failed; the transcript of a past
        // member that is not awake asks; and the records of lost panes are written again while no conversation is awake.
        let other = random.below(3) == 0;
        let next = EVERYONE.into_iter().filter(|_| random.below(4) == 0).find_map(|name| {
            let truth = &self.truth[name];
            let ready = (truth.quoted || truth.repeats && self.closed.contains(name)) && !truth.woken && !truth.open && self.world.body(name).live;
            ready.then_some((name, match (truth.question.is_some(), other) { (true, true) => 10, (true, false) => 48, (false, true) if truth.quoted => 32, _ => 0 }))
        }).or_else(|| EVERYONE.into_iter().filter(|_| random.below(8) == 0).find_map(|name| {
            let truth = &self.truth[name];
            (truth.how == "asleep" && (truth.failed || truth.quoted || truth.long)).then_some((name, if truth.failed || other { 3 } else { 4 }))
        })).or_else(|| EVERYONE.into_iter().filter(|_| random.below(20) == 0).find_map(|name| {
            let past = self.task_of(name).is_some_and(|id| self.past.contains_key(id));
            (past && !self.world.body(name).live && self.world.load_any(name).is_ok_and(|record| record.kind == Kind::Codex)).then_some((name, 24))
        })).or_else(|| (random.below(10) == 0 && EVERYONE.iter().all(|one| !self.world.body(one).live)).then_some(("a", 43)));
        let name = next.map_or_else(|| random.of(&EVERYONE), |(name, _)| name);
        let (truth, body) = (self.truth[name].clone(), self.world.body(name));
        let kind = self.world.load_any(name).map_or(Kind::Other, |record| record.kind);
        let (live, codex) = (body.live, kind == Kind::Codex);
        // Only these are put to sleep, and only these say in words that they ask something.
        let (sleeps, speaks) = (matches!(kind, Kind::Claude | Kind::Codex), !matches!(kind, Kind::Antigravity | Kind::Kimi));
        // It stands at its input box, whatever its last reply asked.
        let over = live && !truth.open && !body.approval;
        // Shifu's record of this one cannot be read: nothing Shifu does reaches it until it can.
        let lost = self.damage.as_ref().is_some_and(|(file, ..)| file.starts_with("agents/"));
        let action = if lost { 20 } else { next.map_or_else(|| random.below(50), |(_, action)| action) };
        let said = |what: &str| format!("{what} {name}");
        if lost && random.below(3) > 0 { return "waiting".into(); }
        match action {
            // Shifu's own sleep, or a close by hand: neither asks what the last reply said (`toSleep`, `closable`).
            0..=2 | 42 if sleeps && over && !truth.woken && truth.messages.is_empty() && body.input == Input::Empty => {
                let told = random.below(2) == 0;
                if told {
                    self.world.hook(name, "SessionEnd", r#"{"session_id":"$"}"#);
                    self.check("sleeping (its own end)");
                    self.world.with(name, |body| body.live = false);
                    self.truth(name).how = "ended";
                    self.check("sleeping (its program gone)");
                    let ended = self.world.load(name);
                    self.world.save(&Agent { asleep: true, ..ended });
                    // Under the version before, when it was not in Past Tasks yet.
                    if random.below(12) < if truth.quoted { 9 } else { 4 } && self.task_of(name).is_none_or(|id| !self.past.contains_key(id)) {
                        self.world.forget_the_line(name);
                        *self.truth(name) = Truth { old: true, reread: true, lost_the_line: truth.long, ..self.truth[name].clone() };
                        self.settle(name);
                    }
                } else {
                    self.world.with(name, |body| body.live = false);
                    self.truth(name).how = "ended";
                    self.check("sleeping (its program gone)");
                    self.world.sleep(name, false);
                }
                *self.truth(name) = Truth { how: "asleep", failed: false, ..self.truth[name].clone() };
                if !self.slept.insert(name) { self.note("slept again after a wake"); }
                said("slept")
            }
            // Its program ends before it is back, or a sub-agent's last tool is told of late.
            4 | 5 if truth.how == "asleep" && random.below(3) > 0 => {
                if random.below(2) == 0 {
                    let begun = random.below(2) == 0;
                    self.world.fail_to_wake(name, begun);
                    self.truth(name).failed = true;
                    if begun && truth.asked.contains(&Asked::InWords) && truth.long { self.note("failed to wake: began, a long question"); }
                    return said("failed-to-wake");
                }
                self.world.hook(name, "PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#);
                said("told-late-of")
            }
            3..=5 if !live => {
                self.world.with(name, |body| body.input = Input::Undrawn);
                // It slept, or it ended some other way.
                let slept = (truth.how == "asleep").then(|| self.world.load(name));
                let how = if slept.is_some() { "woken" } else { "awake" };
                self.world.start(name);
                *self.truth(name) = Truth { woken: true, slept, how, ..truth };
                self.check("starting (its box not drawn)");
                // A Codex may say nothing of its start.
                if codex && random.below(2) == 0 { self.world.found_back(name); } else { self.world.hook(name, "SessionStart", RESUMED); }
                self.check("waking (its box not drawn)");
                if codex { self.world.with(name, |body| body.input = Input::Asks); self.check("asking-as-it-starts"); }
                self.world.with(name, |body| body.input = Input::Empty);
                if how == "woken" {
                    self.world.attempt(name, false, false);
                    self.check("unproven (at its box)");
                    self.world.attempt(name, true, false);
                    self.check("proven (its wake not over)");
                    self.world.end_attempt(name);
                }
                said("woke")
            }
            6 if random.below(3) == 0 => {
                // Some are told that they end, as at a shutdown; a turn that was going is cut off. A transcript is a
                // file: what it asks is asked still.
                for one in EVERYONE {
                    if self.world.body(one).live && random.below(3) == 0 { self.world.hook(one, "SessionEnd", r#"{"session_id":"$"}"#); }
                }
                self.world.lose_panes();
                for one in EVERYONE {
                    self.world.with(one, |body| body.approval = false);
                    if self.truth[one].how != "asleep" { self.truth(one).end("lost"); }
                }
                self.check("restarted (panes lost)");
                // At the next start of any conversation, which may come much later.
                if random.below(3) > 0 { self.world.forget_lost_panes(); }
                "restarted".into()
            }
            43 if EVERYONE.iter().all(|one| !self.world.body(one).live) => { self.world.forget_lost_panes(); "forgot-the-panes".into() }
            // `/clear`, or `/resume` of the session it left before: what each was left on, it is on still, and nothing in the
            // one says that the other finished.
            46 | 47 if over => {
                self.cause(name);
                let (number, then, questions) = self.elsewhere[name].clone();
                let source = random.of(&["clear", "resume"]);
                self.world.hook(name, "SessionStart", &format!(r#"{{"session_id":"{name}.{number}","source":"{source}"}}"#));
                self.world.with(name, |live| live.questions = questions);
                self.elsewhere.insert(name, (1 - number, Truth { messages: vec![], slept: None, failed: false, ended_woken: false, ..truth.clone() }, body.questions));
                *self.truth(name) = Truth { woken: true, messages: truth.messages, how: "awake", ..then };
                said("switched-session")
            }
            // It ends by itself or its pane closes, told of or not, at any time.
            35 | 36 if live => {
                if random.below(2) == 0 { self.world.hook(name, "SessionEnd", r#"{"session_id":"$"}"#); }
                self.world.with(name, |body| *body = Body { live: false, input: Input::Empty, approval: false, ..*body });
                self.truth(name).end("ended");
                said("ended")
            }
            // Its record as one from before waits had ids: the last line of the reply at most. There was no Past Tasks then.
            37..=39 if self.task_of(name).is_none_or(|id| !self.past.contains_key(id)) => {
                let record = self.world.load(name);
                // The count of the person's prompts stays: the questions asked here with `--you` go by it.
                // Nor did that version clear the line of a question taken back: while it is awake it still asks. Or write an
                // empty one: asleep, its reply is read again.
                let stood = truth.quoted && live && !truth.woken;
                let line = if stood { Some("Which?".into()) } else { record.waiting_for.clone().filter(|line| !line.is_empty()) };
                // Nor did it know of a sleep once it was over. A question whose line went with a wake that failed is left in its reply.
                let gone = !live && line.is_none();
                *self.truth(name) = Truth { old: true, reread: truth.reread || gone, lost_the_line: truth.lost_the_line || gone && truth.long, slept: None, ..self.truth[name].clone() };
                self.world.save(&Agent { wait: crate::agent::WaitRecord { person: record.wait.person, ..Default::default() }, waiting_for: line, ..record });
                if stood { self.truth(name).asked.insert(Asked::InWords); }
                self.settle(name);
                said("written-by-an-older-Shifu")
            }
            40 | 41 if codex => {
                self.world.with(name, |body| body.unread = !body.unread);
                said(if body.unread { "transcript-back" } else { "transcript-away" })
            }
            7 => {
                let to = random.of(&EVERYONE);
                let from = (name != to && random.below(3) > 0).then_some(name);
                let id = self.world.ask(from, to);
                self.truth(to).messages.push(id.clone());
                let mut whose = vec![to];
                whose.extend(from);
                for one in &whose { self.cause(one); }
                self.asks.push((id, whose));
                format!("asked {from:?} {to}")
            }
            8 if !self.asks.is_empty() => {
                let (id, whose) = self.asks.swap_remove(random.below(self.asks.len()));
                self.world.write(&format!("asks/{id}.{}", random.of(&["reply", "withdrawn"])), "Yes");
                for one in &whose { self.cause(one); }
                format!("replied {whose:?}")
            }
            9 if over && truth.question.is_none() => {
                let id = self.world.ask_you(name);
                self.truth(name).question = Some(id);
                self.cause(name);
                said("asked-you")
            }
            10 if truth.question.is_some() => {
                self.world.write(&format!("asks/{}.reply", truth.question.unwrap()), "Yes");
                self.truth(name).question = None;
                self.settle(name);
                self.cause(name);
                said("answered-you")
            }
            // It takes its question back, outside a turn.
            48 | 49 if over && !truth.woken && truth.question.is_some() => {
                self.world.withdraw(name, &truth.question.unwrap());
                self.truth(name).question = None;
                self.settle(name);
                // The words of its reply were that question, or the same words before or after it (`ask_you::asks_nothing` goes by
                // the words), unless an older Shifu's record cannot tell.
                if (truth.quoted || truth.repeats) && !truth.old { self.truth(name).asked.remove(&Asked::InWords); }
                self.cause(name);
                said("withdrew")
            }
            11 => {
                let id = self.world.id("m");
                self.world.message(name, &id, "queued");
                self.truth(name).messages.push(id);
                self.cause(name);
                said("messaged")
            }
            // Another conversation's message arrives (never into an open menu): it wakes one that sleeps, and starts a
            // turn. A question in words stands until its conversation's next reply, as everywhere in Shifu; the person
            // has answered nothing.
            12..=14 if !truth.messages.is_empty() && body.input == Input::Empty && !(live && truth.asked.contains(&Asked::ByTool)) => {
                if !live { self.world.wake(name); }
                for id in &truth.messages { self.world.message(name, id, "received"); }
                self.world.hook(name, if kind == Kind::Antigravity { "PreInvocation" } else { "UserPromptSubmit" }, r#"{"session_id":"$","prompt":"m"}"#);
                self.world.finish(name);
                *self.truth(name) = Truth { asked: truth.asked.into_iter().filter(|asked| *asked == Asked::InTranscript).collect(), question: truth.question,
                    how: "awake", ..Default::default() };
                said("delivered")
            }
            // The person writes there, which answers whatever it asked.
            15 | 16 | 44 | 45 if live => {
                self.cause(name);
                self.world.prompt(name);
                *self.truth(name) = Truth { open: true, messages: truth.messages, how: "awake", ..Default::default() };
                // A question asked with `--you` in either session has their word.
                self.elsewhere.get_mut(name).unwrap().1.question = None;
                self.world.with(name, |body| { body.questions = 0; body.approval = false; });
                self.check("working");
                match random.below(12) {
                    0 => { self.world.hook(name, "Interrupt", r#"{"session_id":"$"}"#); said("interrupted") }
                    1..=3 if speaks => {
                        let (long_one, repeats) = (random.below(2) == 0, random.below(2) == 0);
                        self.world.hook(name, "Stop", if long_one { long() } else if repeats { WHICH.into() } else { ASKS.into() }.as_str());
                        *self.truth(name) = Truth { open: false, long: long_one, repeats: repeats && !long_one, ..self.truth[name].clone() };
                        self.truth(name).asked.insert(Asked::InWords);
                        said("ended-on-a-question")
                    }
                    4 => {
                        self.world.hook(name, "Stop", r#"{"session_id":"$","last_assistant_message":"Done.","background_tasks":[{"id":"1"}]}"#);
                        said("left-work-running")
                    }
                    5 => {
                        self.world.hook(name, "PermissionRequest", r#"{"session_id":"$","tool_name":"Bash","tool_input":{"command":"git push"}}"#);
                        said("wants-approval")
                    }
                    10 | 11 if speaks => {
                        let in_words = random.below(3) > 0;
                        let id = self.world.end_on_a_question(name, in_words);
                        *self.truth(name) = Truth { open: false, quoted: true, long: !in_words, question: Some(id), ..self.truth[name].clone() };
                        self.truth(name).asked.insert(Asked::InWords);
                        said("ended-on-its-own-question")
                    }
                    7 => {
                        self.world.hook(name, "Stop", WORDLESS);
                        self.truth(name).open = false;
                        said("ended-without-its-words")
                    }
                    6 => { self.world.hook(name, "PreToolUse", MENU); self.truth(name).asked.insert(Asked::ByTool); said("asks-by-tool") }
                    _ => { self.world.finish(name); self.truth(name).open = false; said("finished-a-turn") }
                }
            }
            17 if live => {
                let input = if body.input == Input::Empty { Input::Draft(random.below(DRAFTS.len())) } else { Input::Empty };
                self.world.with(name, |body| body.input = input);
                said(if input == Input::Empty { "undrafted" } else { "drafted" })
            }
            // Late, to one that came back: something came, though no turn of its own.
            18 if over && truth.woken => {
                self.world.hook(name, "PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#);
                *self.truth(name) = Truth { slept: None, how: "awake", ..self.truth[name].clone() };
                said("told-late-of")
            }
            18 if over => {
                self.world.hook(name, "PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#);
                self.truth(name).open = true;
                self.cause(name);
                said("sub-agent-of")
            }
            19 if self.damage.is_none() => {
                let (file, whose) = [("asks/ask-bad.json".to_string(), None), (format!("inbox/{name}/bad.json"), Some(name)), (format!("agents/{name}.json"), Some(name)),
                    ("signoffs/t-1.jsonl".into(), Some("a"))][random.below(4)].clone();
                // The sign-offs are `t-1`'s, whoever is in it now.
                if file.starts_with("signoffs") && self.task_of("a") != Some("t-1") { return "waiting".into(); }
                let before = fs::read_to_string(self.world.cfg.home.join(&file)).ok();
                self.world.write(&file, "{");
                self.damage = Some((file, before, whose));
                "damaged".into()
            }
            20 | 21 if self.damage.is_some() => {
                let (file, before, _) = self.damage.take().unwrap();
                match before { Some(text) => self.world.write(&file, &text), None => self.world.remove(&file) }
                "repaired".into()
            }
            22 => {
                // To the other task, out of any, or into one. What a member needs goes with it.
                let from = self.task_of(name);
                let to = if from.is_some() && random.below(2) == 0 { None } else { Some(["t-1", "t-2"][random.below(2)]) };
                if from == to || matches!(&self.damage, Some((file, ..)) if file.starts_with("signoffs")) { return "waiting".into(); }
                for members in self.tasks.values_mut() { members.retain(|one| *one != name); }
                if let Some(to) = to { self.tasks.get_mut(to).unwrap().push(name); }
                let tasks: Vec<_> = self.tasks.iter().map(|(id, members)| (*id, members.as_slice())).collect();
                self.world.write_tasks(&tasks);
                format!("member {name} {from:?} {to:?}")
            }
            23 if !self.damage.as_ref().is_some_and(|(file, ..)| file.starts_with("signoffs")) => {
                let (by, verdict) = [(Some("a"), "approved"), (None, "approved"), (Some("a"), "changes"), (None, "changes")][random.below(4)];
                self.signoffs.push((by, verdict));
                self.world.write("signoffs/t-1.jsonl", &signoffs(&self.signoffs));
                if by.is_some() && let Some(past) = self.past.get_mut("t-1") { past.signed = true; }
                format!("{} {verdict}", if by.is_some() { "signed" } else { "signed-by-the-person" })
            }
            // No hook tells of either. A transcript can show its question at any time, also once its conversation ended.
            24 if codex => {
                self.world.with(name, |body| body.questions = 1);
                self.truth(name).asked.insert(Asked::InTranscript);
                said("asks-in-its-transcript")
            }
            24 if over => { self.world.with(name, |body| body.approval = true); said("wants-computer-use") }
            25 if over => {
                self.world.hook(name, "SessionStart", r#"{"session_id":"$","source":"compact"}"#);
                said("compacted")
            }
            26 => {
                // How a task is shown, and what is never read for it.
                for members in self.tasks.values_mut() { members.reverse(); }
                let tasks: Vec<_> = self.tasks.iter().map(|(id, members)| (*id, members.as_slice())).collect();
                self.world.write_tasks(&tasks);
                self.world.write("asks/ask-1.lock", "");
                "reordered".into()
            }
            // The person clears what they had typed there.
            33 | 34 if live && body.input != Input::Empty => { self.world.with(name, |body| body.input = Input::Empty); said("undrafted") }
            32 if speaks && over && !truth.woken => {
                let repeats = random.below(2) == 0;
                self.world.hook(name, "Stop", if repeats { WHICH } else { ASKS });
                *self.truth(name) = Truth { long: false, quoted: false, repeats, ..self.truth[name].clone() };
                self.truth(name).asked.insert(Asked::InWords);
                self.cause(name);
                said("asks-after-all")
            }
            // The person sees to everything that waits there, and it finishes its turn.
            27..=31 if !self.finished_one(name) || body.input != Input::Empty || !sleeps && !live => {
                self.cause(name);
                if !live { self.world.wake(name); }
                for id in truth.messages { self.world.message(name, &id, "received"); }
                if let Some(id) = truth.question { self.world.write(&format!("asks/{id}.reply"), "Yes"); }
                self.world.with(name, |body| *body = Body { live: true, ..Default::default() });
                self.world.turn(name);
                *self.truth(name) = Truth { how: "awake", ..Default::default() };
                self.elsewhere.get_mut(name).unwrap().1.question = None;
                said("settled")
            }
            _ => "waiting".into(),
        }
    }
}

/// Two tasks and a conversation in neither: sleeps, ends, wakes, restarts and lost panes in any order, questions of every
/// kind and their answers, messages, turns, approvals, drafts, records of an older Shifu, damage, and members coming and
/// going, with the rule checked after every record that changed.
#[test]
fn seeded_random_walk_a_past_task_stays_without_a_cause_and_comes_back_with_one() {
    let mut random = Random(0x636);
    let (mut reached, mut wrong) = (BTreeMap::new(), BTreeMap::new());
    let (rounds, steps) = (400, 80);
    for round in 0..rounds {
        // A task with any other kind of agent in it cannot be moved: one round in three has one, and another outside.
        let (box_of, other) = (|place: usize| BOXES[round / place % 2], KINDS[round / 3 % 9]);
        let kinds = [if round % 3 == 0 { other } else { box_of(1) }, "codex", box_of(2), box_of(4), if round % 3 == 1 { other } else { box_of(8) }];
        let mut walk = Walk::new(kinds, std::mem::take(&mut reached), std::mem::take(&mut wrong));
        for _ in 0..steps {
            let did = walk.step(&mut random);
            walk.check(&did);
            for id in ["t-1", "t-2"] {
                if !walk.past.contains_key(id) && random.below(2) == 0 { walk.try_move(id); }
            }
        }
        (reached, wrong) = (walk.reached, walk.wrong);
    }
    let seen: Vec<_> = reached.iter().map(|(what, times)| format!("{what}: {times}")).collect();
    println!("Past Tasks walk: {} steps, {} kinds of state\n{}", rounds * steps, reached.len(), seen.join("\n"));
    let broken: Vec<_> = wrong.iter().map(|(what, (times, first))| format!("{times} times {what}\n    {first}")).collect();
    assert!(broken.is_empty(), "the rule was broken in {} ways:\n{}", broken.len(), broken.join("\n"));
    let mut floors: Vec<String> = KINDS.iter().filter(|kind| !BOXES.contains(kind)).map(|kind| format!("never moved: {kind}")).collect();
    floors.extend([
        "moved asleep", "moved awake", "move refused",
        "may move: claude asleep", "may move: codex asleep", "may move: claude awake, an older record", "may move: claude asleep, an older record",
        "may move: codex awake, an older record", "may move: codex asleep, an older record",
        // Woken from sleep, as while it slept (#645): also from one of an earlier version, a second time, or after a wake that failed.
        "may move: claude woken", "may move: codex woken", "may move: claude woken, an older record", "may move: codex woken, an older record",
        "slept again after a wake", "may move: a wake of it failed, asleep", "may move: a wake of it failed, woken", "failed to wake: began, a long question",
        "may move: its question taken back, woken", "may move: its question taken back, woken, an older record",
        "not moved: ended after it was woken, and opened again", "not moved: woken by the version before",
        "refused: InWords woken", "refused: InTranscript woken", "refused: asked-you woken", "refused: messages woken", "only main moves: InWords woken",
        "Stays after told-late-of", "Stays after starting", "Shows after starting", "Shows after asking-as-it-starts", "Shows after unproven", "Stays after proven",
        "may move: its question taken back, awake", "may move: its question taken back, asleep",
        "may move: its question taken back, asleep, an older record", "not moved: asks again as before, asleep, an older record",
        // What main moved with a question open: the two ways it had to lose one.
        "only main moves: InWords awake", "only main moves: InWords asleep",
        // Without a cause.
        "Stays after slept", "Stays after sleeping", "Stays after woke", "Stays after failed-to-wake", "Stays after told-late-of", "Stays after withdrew", "Stays after ended-on-its-own-question", "Stays after restarted", "Stays after forgot-the-panes", "Stays after ended",
        "Stays after asked", "Stays after replied", "Stays after asked-you", "Stays after answered-you", "Stays after messaged", "Stays after delivered",
        "Stays after working", "Stays after finished-a-turn", "Stays after ended-on-a-question", "Stays after ended-without-its-words", "Stays after asks-by-tool", "Stays after wants-approval",
        "Stays after asks-in-its-transcript", "Stays after member", "Stays after signed-by-the-person", "may move: awaits the person's sign-off", "Stays after switched-session", "Stays after compacted", "Stays after reordered",
        "Stays after repaired", "Stays after undrafted", "Stays after transcript-back",
        // In doubt.
        "Shows after damaged", "Shows after drafted", "Shows after transcript-away", "Shows after waking",
        // With one.
        "Returns after asked", "Returns after replied", "Returns after asked-you", "Returns after messaged", "Returns after working",
        "Returns after asks-after-all", "Returns after asks-in-its-transcript", "Returns after wants-computer-use", "Returns after sub-agent-of",
        "Returns after switched-session", "Returns after member", "Returns after signed", "Returns after signed-by-the-person", "Returns after repaired",
        // One question of each kind, and nothing else, in a conversation in each state it can be left in.
        "refused: InWords awake", "refused: InWords asleep", "refused: InWords ended", "refused: InWords lost",
        "refused: ByTool+open awake", "refused: ByTool+open ended", "refused: ByTool+open lost",
        "refused: InTranscript awake", "refused: InTranscript asleep", "refused: InTranscript ended", "refused: InTranscript lost",
        "refused: asked-you awake", "refused: asked-you asleep", "refused: asked-you ended", "refused: asked-you lost",
        "in Past Tasks: InTranscript awake", "in Past Tasks: InTranscript asleep", "in Past Tasks: InTranscript ended", "in Past Tasks: InTranscript lost",
    ].map(String::from));
    for what in &floors {
        assert!(reached.get(what).is_some_and(|times| *times >= 3), "the walk hardly reached {what:?}:\n{}", seen.join("\n"));
    }
}
