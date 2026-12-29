use super::*;
use crate::hook::{apply_event, parse_input};
use crate::test_common::test_dir::{TestDir, root};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

/// What the running system would say of a conversation.
#[derive(Clone, Copy, Default, PartialEq)]
struct Body {
    /// Its pane is there, with its program in it.
    live: bool,
    /// Text typed into its input box and not sent.
    draft: bool,
    /// Unanswered question tools in its transcript that no hook reported.
    questions: usize,
    /// A computer-use approval that waits for the person.
    approval: bool,
}

/// Two tasks and a conversation in neither, as real records in a home of its own. Panes, transcripts and computer use
/// are stood in for (`Body`).
struct World {
    cfg: Config,
    bodies: RefCell<HashMap<String, Body>>,
    /// Its input boxes, processes and transcripts cannot be read now.
    dark: Cell<bool>,
    now: u64,
    made: u64,
    dir: TestDir,
}

impl System for World {
    fn questions(&self, session: &str) -> Res<usize> {
        if self.dark.get() { return Err("no transcript".into()); }
        // Sessions here are named `<conversation>.<number>`.
        Ok(self.body(session.split('.').next().unwrap()).questions)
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
        if self.body(&record.name).draft { Err(Stop::Unclear("the input box has a draft or cannot be read".into())) } else { Ok(()) }
    }
    fn drafted(&self, record: &Agent) -> bool { self.body(&record.name).draft && !self.dark.get() }
}

const STOP: &str = r#"{"session_id":"$","last_assistant_message":"Done."}"#;

impl World {
    /// `t-1` holds `a` (Claude) and `b` (Codex), `t-2` holds `c` and `d`, and `e` is in no task. Each has one finished
    /// turn behind it and waits at its input box.
    fn new(tag: &str) -> World {
        let dir = TestDir::create(root().join(format!("past-{tag}"))).unwrap();
        for folder in ["agents", "asks", "inbox", "signoffs", "supervision", "snoozes"] { fs::create_dir(dir.path().join(folder)).unwrap(); }
        let cfg = Config { home: dir.path().to_path_buf(), socket: "past-tasks-private".into(), shifu_bin: "/fixture/shifu".into(), user_statusline: None };
        let mut world = World { cfg, bodies: Default::default(), dark: Default::default(), now: 1000, made: 0, dir };
        world.write_tasks(&[("t-1", &["a", "b"]), ("t-2", &["c", "d"])]);
        for name in ["a", "b", "c", "d", "e"] {
            let kind = if matches!(name, "b" | "d") { "codex" } else { "claude" };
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

    fn load(&self, name: &str) -> Agent { record(&self.cfg, name).unwrap() }

    /// Saved with a new revision, as `agent::save` does; any status but Exited ends a sleep.
    fn save(&self, record: &Agent) {
        let asleep = record.asleep && record.status == Status::Exited;
        self.write(&format!("agents/{}.json", record.name), &serde_json::to_string(&Agent { rev: record.rev + 1, asleep, ..record.clone() }).unwrap());
    }

    fn tick(&mut self) -> u64 { self.now += 1; self.now }

    /// An event of conversation `name`'s hooks, `$` its session.
    fn hook(&mut self, name: &str, event: &str, input: &str) {
        let (record, now) = (self.load(name), self.tick());
        let input = parse_input(&input.replace('$', record.session_id.as_deref().unwrap_or_default()));
        self.save(&apply_event(&record, event, &input, now));
    }

    /// The person writes a prompt there.
    fn prompt(&mut self, name: &str) {
        self.with(name, |body| body.draft = false);
        self.hook(name, "UserPromptSubmit", r#"{"session_id":"$","prompt":"go on"}"#);
        let mut record = self.load(name);
        record.wait.person += 1;
        self.save(&record);
    }

    fn turn(&mut self, name: &str) { self.prompt(name); self.hook(name, "Stop", STOP); }

    /// Shifu's own sleep (`close_idle`): by the record alone, or after the agent's own SessionEnd.
    fn sleep(&mut self, name: &str, told: bool) {
        if told { self.hook(name, "SessionEnd", r#"{"session_id":"$"}"#); }
        self.with(name, |body| { body.live = false; body.draft = false; });
        let (record, now) = (self.load(name), self.tick());
        if told { self.save(&Agent { asleep: true, ..record }); }
        else { self.save(&Agent { status: Status::Exited, status_since: now, turn_done: false, asleep: true, ..record }); }
    }

    /// It comes back by itself, as one shown when the app opens does: the record first, then its own start.
    fn wake(&mut self, name: &str) {
        let record = self.load(name).relaunching(Status::Starting, false);
        self.with(name, |body| body.live = true);
        self.save(&Agent { pane_id: Some("%9".into()), window_id: Some("@9".into()), ..record });
        self.hook(name, "SessionStart", r#"{"session_id":"$","source":"resume"}"#);
    }

    /// The tmux server is gone, and every pane and unsent word with it.
    fn lose_panes(&self) {
        for body in self.bodies.borrow_mut().values_mut() { body.live = false; body.draft = false; }
    }

    /// What `Tmux::forget_lost_panes` then writes, at the next start of any conversation.
    fn forget_lost_panes(&mut self) {
        let now = self.tick();
        for name in ["a", "b", "c", "d", "e"] {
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
    assert!(world.look("t-1", None).unwrap().unclear[0].contains("not confirmed finished"));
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
    // A draft typed past Shifu's window is seen only in the box itself, asleep or not when the task was moved.
    world.with("a", |body| body.draft = true);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows);
    world.with("a", |body| body.draft = false);
    world.sleep("a", false);
    world.wake("a");
    world.with("a", |body| body.draft = true);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Shows);
    world.with("a", |body| body.draft = false);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
}

/// As the window opens its terminals are drawn again, a busy tmux answers late, a transcript may have been compressed:
/// what was found finished, with nothing begun since, is not unfinished for that. A move does ask for certainty.
#[test]
fn a_restart_that_finds_boxes_and_transcripts_unreadable_leaves_a_past_task_where_it_is() {
    let mut world = World::new("dark");
    let kept = world.moved("t-1");
    world.dark.set(true);
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    assert_eq!(world.look("t-1", None).unwrap().unclear.len(), 2);
    world.sleep("b", false);
    world.wake("b");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
}

#[test]
fn a_task_whose_conversations_ended_without_sleeping_can_be_moved() {
    let mut world = World::new("ended");
    // After a Mac restart: the panes are gone, and at the next start their records say so. Neither one is asleep.
    world.lose_panes();
    world.moved("t-1");
    world.forget_lost_panes();
    assert!(!world.load("a").asleep);
    let kept = world.moved("t-1");
    assert_eq!(world.verdict("t-1", &kept), Verdict::Stays);
    // One that closed itself, or came back and ended again: its record no longer says its last turn finished.
    world.wake("a");
    world.hook("a", "SessionEnd", r#"{"session_id":"$"}"#);
    world.lose_panes();
    assert!(!world.load("a").turn_done);
    world.moved("t-1");
    // Something unfinished in it still keeps it in the list.
    let refused = |change: &dyn Fn(&mut World)| {
        let mut world = World::new("ended-unfinished");
        change(&mut world);
        world.lose_panes();
        world.forget_lost_panes();
        let found = world.look("t-1", None).unwrap();
        assert_eq!(found.reasons.len() + found.unclear.len(), 1, "{found:?}");
    };
    refused(&|world| world.prompt("a"));
    refused(&|world| { world.prompt("a"); world.hook("a", "Interrupt", r#"{"session_id":"$"}"#); });
    // Another reply in the finished one's place, which asks; its own end then takes the wait with it.
    refused(&|world| { world.hook("a", "Stop", r#"{"session_id":"$","last_assistant_message":"Shall I merge?"}"#); world.hook("a", "SessionEnd", r#"{"session_id":"$"}"#); });
    refused(&|world| { let new = world.load("a"); world.save(&Agent { prompted: Some(false), turn_done: false, wait: Default::default(), ..new }); });
    refused(&|world| world.hook("a", "PostToolUse", r#"{"session_id":"$","tool_name":"Bash","agent_id":"sub-1"}"#));
    refused(&|world| { world.prompt("a"); world.hook("a", "Stop", r#"{"session_id":"$","last_assistant_message":"Shall I merge?"}"#); });
    refused(&|world| { world.prompt("a"); world.hook("a", "Stop", r#"{"session_id":"$","last_assistant_message":"Done.","background_tasks":[{"id":"1"}]}"#); });
    // From before turns were counted, and no longer marked finished: not known to be.
    refused(&|world| { let old = world.load("a"); world.save(&Agent { turn_done: false, wait: Default::default(), ..old }); });
    // Yet one that still is, is.
    let world = World::new("ended-old");
    let old = world.load("a");
    world.save(&Agent { wait: crate::agent::WaitRecord { begun: 0, done: 0, ..old.wait.clone() }, ..old });
    world.lose_panes();
    world.moved("t-1");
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
fn a_recorded_signoff_waits_for_the_person_until_they_sign() {
    let world = World::new("signoffs");
    let line = |by: serde_json::Value| format!("{}\n", json!({"task_id": "t-1", "by": by, "verdict": "approved", "at": 1, "task": "Task", "checked": "Checked rows", "commit": null}));
    world.write("signoffs/t-1.jsonl", &line(json!("a")));
    assert_eq!(world.look("t-1", None).unwrap().reasons, ["Awaiting your sign-off"]);
    world.write("signoffs/t-1.jsonl", &line(json!(null)));
    world.moved("t-1");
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
}

/// A saved mark is compared by later versions too.
#[test]
fn a_mark_is_the_same_in_every_version() {
    let of = |fields: &[&str]| { let mut mark = Mark(0xcbf2_9ce4_8422_2325); for field in fields { mark.add(field); } format!("{:016x}", mark.0) };
    assert_eq!(of(&["t-1", "/work"]), "c476083ed453e113");
    assert_ne!(of(&["ab", "c"]), of(&["a", "bc"]));
}

#[test]
fn text_is_seen_only_in_a_box_that_is_drawn() {
    let rule = "─".repeat(40);
    let claude = |text: &str| format!("❯ an earlier prompt\n\nIts answer\n{rule}\n❯ {text}\n{rule}\n  ⏵⏵ bypass permissions on");
    assert!(holds_text(Kind::Claude, &claude("half a reply"), None));
    assert!(holds_text(Kind::Claude, &format!("\x1b[1mTitle\x1b[0m\n\x1b[2m{rule}\x1b[0m\n❯ half\n  a reply\n\x1b[2m{rule}\x1b[0m\n"), None));
    assert!(!holds_text(Kind::Claude, &claude(""), None));
    assert!(!holds_text(Kind::Claude, &claude("\x1b[2mTry this next\x1b[0m"), None), "Claude's own suggestion");
    assert!(!holds_text(Kind::Claude, "❯ an earlier prompt\n\nIts answer", None), "its history, before its box is drawn");
    let codex = |text: &str| format!("{rule}\n\x1b[1m›\x1b[0m {text}\n{rule}\n  ? for shortcuts");
    assert!(holds_text(Kind::Codex, &codex("half a reply"), None));
    assert!(!holds_text(Kind::Codex, &codex("\x1b[2mAsk Codex to do anything\x1b[0m"), None));
    assert!(!holds_text(Kind::Kimi, &codex("half a reply"), None), "a box Shifu cannot read");
}

/// `World`, where something happens while the check is at its members.
struct Meanwhile<'a>(&'a World, &'a dyn Fn(&World));

impl System for Meanwhile<'_> {
    fn questions(&self, session: &str) -> Res<usize> { self.0.questions(session) }
    fn approval(&self, name: &str) -> Option<&'static str> { (self.1)(self.0); self.0.approval(name) }
    fn status(&self, record: &Agent) -> Res<Status> { self.0.status(record) }
    fn at_rest(&self, record: &Agent) -> Result<(), Stop> { self.0.at_rest(record) }
    fn drafted(&self, record: &Agent) -> bool { self.0.drafted(record) }
}

#[test]
fn what_comes_while_a_task_is_looked_at_counts_against_it() {
    let world = World::new("meanwhile");
    let kept = world.moved("t-1");
    let sign = |w: &World| w.write("signoffs/t-1.jsonl", "{\"task_id\":\"t-1\",\"by\":\"a\",\"verdict\":\"approved\",\"at\":1,\"task\":\"Task\",\"checked\":\"Checked rows\",\"commit\":null}\n");
    for kept in [None, Some(kept.as_str())] {
        assert_eq!(check_with(&world.cfg, "t-1", kept, &Meanwhile(&world, &sign)).unwrap().reasons, ["Awaiting your sign-off"]);
        world.remove("signoffs/t-1.jsonl");
    }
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

/// What the walk knows of a conversation without reading a record: what the person would say of it.
#[derive(Clone, Default)]
struct Truth {
    /// Its last turn has not finished, or finished on something for the person.
    open: bool,
    /// It came back by itself and was given nothing since.
    woken: bool,
    /// Its messages that have not reached it.
    messages: Vec<String>,
    /// Its own question to the person.
    question: Option<String>,
}

/// One walk's state beside its `World`.
struct Walk {
    world: World,
    truth: HashMap<&'static str, Truth>,
    tasks: BTreeMap<&'static str, Vec<&'static str>>,
    /// The mark each task was moved with, and whether something has since come to it or changed who is in it.
    past: HashMap<&'static str, (String, bool)>,
    asks: Vec<(String, Vec<&'static str>)>,
    /// Records that cannot be read now, and what to do to them so that they can: the file, its text, whose it is.
    damage: Option<(String, Option<String>, Option<&'static str>)>,
    signed: bool,
    reached: BTreeMap<String, usize>,
}

const EVERYONE: [&str; 5] = ["a", "b", "c", "d", "e"];

impl Walk {
    fn new(reached: BTreeMap<String, usize>) -> Walk {
        Walk {
            world: World::new("walk"), truth: EVERYONE.iter().map(|name| (*name, Truth::default())).collect(),
            tasks: [("t-1", vec!["a", "b"]), ("t-2", vec!["c", "d"])].into(), past: HashMap::new(), asks: vec![], damage: None, signed: false, reached,
        }
    }

    fn note(&mut self, what: &str) { *self.reached.entry(what.to_string()).or_default() += 1; }

    fn task_of(&self, name: &str) -> Option<&'static str> { self.tasks.iter().find(|(_, members)| members.contains(&name)).map(|(id, _)| *id) }

    /// Something happened to this conversation that its task is to come back for.
    fn cause(&mut self, name: &str) {
        if let Some(id) = self.task_of(name) && let Some((_, cause)) = self.past.get_mut(id) { *cause = true; }
    }

    fn truth(&mut self, name: &str) -> &mut Truth { self.truth.get_mut(name).unwrap() }

    /// Whether anything about this task cannot be told now.
    fn doubt(&self, id: &str) -> bool {
        self.damage.as_ref().is_some_and(|(_, _, whose)| whose.is_none_or(|name| self.task_of(name) == Some(id)))
            || self.tasks[id].iter().any(|name| self.world.body(name).draft)
    }

    fn finished_one(&self, name: &str) -> bool {
        let (truth, body) = (&self.truth[name], self.world.body(name));
        !truth.open && truth.messages.is_empty() && truth.question.is_none() && body.questions == 0 && !body.approval
    }

    /// Nothing in this task is unfinished, going by what happened in it.
    fn finished(&self, id: &str) -> bool {
        self.tasks[id].iter().all(|name| self.finished_one(name)) && !(id == "t-1" && self.signed)
    }

    /// The rule, both ways, for every task in Past Tasks.
    fn check(&mut self, step: &str) {
        for id in ["t-1", "t-2"] {
            let Some((mark, cause)) = self.past.get(id).cloned() else { continue };
            let verdict = self.world.verdict(id, &mark);
            // What waits for the person counts for as long as it does; what came to the task counts for good.
            let expected: &[Verdict] = match (cause || !self.finished(id), self.doubt(id)) {
                (false, false) => &[Verdict::Stays],
                (false, true) => &[Verdict::Shows],
                (true, false) => &[Verdict::Returns],
                // It shows either way; its choice goes once what cannot be read now can be.
                (true, true) => &[Verdict::Shows, Verdict::Returns],
            };
            assert!(expected.contains(&verdict), "{step}: {id} {verdict:?}, not {expected:?}: {:?}", self.world.look(id, Some(&mark)));
            assert!(verdict != Verdict::Stays || self.finished(id), "{step}: {id} hides unfinished work");
            self.note(&format!("{verdict:?} after {}", step.split(' ').next().unwrap()));
            if verdict == Verdict::Returns { self.past.remove(id); }
        }
    }

    /// The person moves the task, which goes through exactly when everything in it is finished and at rest.
    fn try_move(&mut self, id: &'static str) {
        let ready = self.finished(id) && !self.doubt(id)
            && self.tasks[id].iter().all(|name| !(self.truth[name].woken && self.world.body(name).live));
        match self.world.look(id, None) {
            Ok(found) if found.reasons.is_empty() && found.unclear.is_empty() => {
                assert!(ready, "{id} was moved with something unfinished in it");
                let awake = self.tasks[id].iter().filter(|name| self.world.body(name).live).count();
                self.note(if awake == 0 { "moved ended" } else { "moved awake" });
                self.past.insert(id, (found.fingerprint, false));
            }
            found => { assert!(!ready, "{id} was refused: {found:?}"); self.note("move refused"); }
        }
    }

    fn step(&mut self, random: &mut Random) -> String {
        let name = random.of(&EVERYONE);
        let live = self.world.body(name).live;
        let idle = live && !self.truth[name].open && self.truth[name].question.is_none() && !self.world.body(name).approval;
        // Shifu's record of this one cannot be read: nothing Shifu does reaches it until it can.
        let lost = self.damage.as_ref().is_some_and(|(file, ..)| file.starts_with("agents/"));
        let action = if lost { 20 } else { random.below(35) };
        let said = |what: &str| format!("{what} {name}");
        if lost && random.below(3) > 0 { return "waiting".into(); }
        match action {
            0..=2 if idle && !self.truth[name].woken && self.truth[name].messages.is_empty() && !self.world.body(name).draft && self.world.body(name).questions == 0 => {
                let told = random.below(2) == 0;
                if told {
                    self.world.hook(name, "SessionEnd", r#"{"session_id":"$"}"#);
                    self.check("sleeping (its own end)");
                    self.world.with(name, |body| body.live = false);
                    self.check("sleeping (its program gone)");
                    let ended = self.world.load(name);
                    self.world.save(&Agent { asleep: true, ..ended });
                } else {
                    self.world.with(name, |body| body.live = false);
                    self.check("sleeping (its program gone)");
                    self.world.sleep(name, false);
                }
                said("slept")
            }
            3..=5 if !live => {
                self.world.wake(name);
                self.truth(name).woken = true;
                said("woke")
            }
            6 if random.below(3) == 0 => {
                // Some are told that they end, as at a shutdown; a turn that was going is cut off.
                for one in EVERYONE {
                    if self.world.body(one).live && random.below(3) == 0 { self.world.hook(one, "SessionEnd", r#"{"session_id":"$"}"#); }
                }
                self.world.lose_panes();
                for one in EVERYONE { self.world.with(one, |body| { body.questions = 0; body.approval = false; }); }
                self.check("restarted (panes lost)");
                self.world.forget_lost_panes();
                "restarted".into()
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
            9 if idle && self.truth[name].question.is_none() => {
                let id = self.world.ask_you(name);
                self.truth(name).question = Some(id);
                self.cause(name);
                said("asked-you")
            }
            10 if self.truth[name].question.is_some() => {
                let id = self.truth(name).question.take().unwrap();
                self.world.write(&format!("asks/{id}.reply"), "Yes");
                self.cause(name);
                said("answered-you")
            }
            11 => {
                let id = self.world.id("m");
                self.world.message(name, &id, "queued");
                self.truth(name).messages.push(id);
                self.cause(name);
                said("messaged")
            }
            // A message arrives: it wakes one that sleeps, and starts a turn.
            12..=14 if !self.truth[name].messages.is_empty() && !self.world.body(name).draft => {
                if !live { self.world.wake(name); }
                for id in std::mem::take(&mut self.truth(name).messages) { self.world.message(name, &id, "received"); }
                self.world.hook(name, "UserPromptSubmit", r#"{"session_id":"$","prompt":"m"}"#);
                self.world.hook(name, "Stop", STOP);
                *self.truth(name) = Truth { question: self.truth[name].question.clone(), ..Default::default() };
                said("delivered")
            }
            15 | 16 if live => {
                self.cause(name);
                self.world.prompt(name);
                // Their word there answers what it asked.
                *self.truth(name) = Truth { open: true, messages: std::mem::take(&mut self.truth(name).messages), ..Default::default() };
                self.world.with(name, |body| { body.questions = 0; body.approval = false; });
                self.check("working");
                match random.below(6) {
                    0 => { self.world.hook(name, "Interrupt", r#"{"session_id":"$"}"#); said("interrupted") }
                    1 => { self.world.hook(name, "Stop", r#"{"session_id":"$","last_assistant_message":"Shall I merge?"}"#); said("ended-on-a-question") }
                    2 => { self.world.hook(name, "Stop", r#"{"session_id":"$","last_assistant_message":"Done.","background_tasks":[{"id":"1"}]}"#); said("left-work-running") }
                    3 => {
                        self.world.hook(name, "PermissionRequest", r#"{"session_id":"$","tool_name":"Bash","tool_input":{"command":"git push"}}"#);
                        said("wants-approval")
                    }
                    _ => { self.world.hook(name, "Stop", STOP); self.truth(name).open = false; said("finished-a-turn") }
                }
            }
            17 if live => {
                let there = self.world.body(name).draft;
                self.world.with(name, |body| body.draft = !there);
                said(if there { "undrafted" } else { "drafted" })
            }
            18 if idle && !self.truth[name].woken => {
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
                self.cause(name);
                for members in self.tasks.values_mut() { members.retain(|one| *one != name); }
                if let Some(to) = to { self.tasks.get_mut(to).unwrap().push(name); }
                self.cause(name);
                let tasks: Vec<_> = self.tasks.iter().map(|(id, members)| (*id, members.as_slice())).collect();
                self.world.write_tasks(&tasks);
                format!("member {name} {from:?} {to:?}")
            }
            23 if !self.damage.as_ref().is_some_and(|(file, ..)| file.starts_with("signoffs")) => {
                self.signed = !self.signed;
                let by = if self.signed { json!("a") } else { json!(null) };
                self.world.write("signoffs/t-1.jsonl", &format!("{}\n", json!({"task_id": "t-1", "by": by, "verdict": "approved", "at": 1, "task": "Task", "checked": "Checked", "commit": null})));
                "signed".into()
            }
            24 if idle => {
                // Neither has a hook: only a look at the transcript or at the requests tells.
                if matches!(name, "b" | "d") { self.world.with(name, |body| body.questions = 1); } else { self.world.with(name, |body| body.approval = true); }
                said("wants-an-answer")
            }
            25 if live && !self.truth[name].open => {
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
            33 | 34 if live && self.world.body(name).draft => { self.world.with(name, |body| body.draft = false); said("undrafted") }
            32 if idle && !self.truth[name].woken => {
                self.world.hook(name, "Stop", r#"{"session_id":"$","last_assistant_message":"Shall I merge?"}"#);
                self.truth(name).open = true;
                self.cause(name);
                said("asks-after-all")
            }
            // The person sees to everything that waits there, and it finishes its turn.
            27..=31 if !self.finished_one(name) || self.world.body(name).draft => {
                self.cause(name);
                if !live { self.world.wake(name); }
                let truth = std::mem::take(self.truth(name));
                for id in truth.messages { self.world.message(name, &id, "received"); }
                if let Some(id) = truth.question { self.world.write(&format!("asks/{id}.reply"), "Yes"); }
                self.world.with(name, |body| *body = Body { live: true, ..Default::default() });
                self.world.turn(name);
                said("settled")
            }
            _ => "waiting".into(),
        }
    }
}

/// Two tasks and a conversation in neither: sleeps, wakes, restarts, lost panes, questions, answers, messages, turns,
/// approvals, drafts, damage and members coming and going, with the rule checked after every record that changed.
#[test]
fn seeded_random_walk_a_past_task_stays_without_a_cause_and_comes_back_with_one() {
    let mut random = Random(0x636);
    let mut reached = BTreeMap::new();
    let (rounds, steps) = (200, 80);
    for _ in 0..rounds {
        let mut walk = Walk::new(std::mem::take(&mut reached));
        for _ in 0..steps {
            let did = walk.step(&mut random);
            walk.check(&did);
            for id in ["t-1", "t-2"] {
                if !walk.past.contains_key(id) && random.below(2) == 0 { walk.try_move(id); }
            }
        }
        reached = walk.reached;
    }
    let seen: Vec<_> = reached.iter().map(|(what, times)| format!("{what}: {times}")).collect();
    println!("Past Tasks walk: {} steps, {} kinds of state\n{}", rounds * steps, reached.len(), seen.join("\n"));
    for what in [
        "moved ended", "moved awake", "move refused",
        // Without a cause.
        "Stays after slept", "Stays after sleeping", "Stays after woke", "Stays after restarted", "Stays after asked", "Stays after replied",
        "Stays after asked-you", "Stays after answered-you", "Stays after messaged", "Stays after delivered", "Stays after working",
        "Stays after finished-a-turn", "Stays after wants-approval", "Stays after wants-an-answer", "Stays after member", "Stays after signed",
        "Stays after compacted", "Stays after reordered", "Stays after repaired", "Stays after undrafted",
        // In doubt.
        "Shows after damaged", "Shows after drafted",
        // With one.
        "Returns after asked", "Returns after replied", "Returns after asked-you", "Returns after messaged", "Returns after working",
        "Returns after asks-after-all", "Returns after wants-an-answer", "Returns after sub-agent-of", "Returns after member", "Returns after signed", "Returns after repaired",
    ] {
        assert!(reached.get(what).is_some_and(|times| *times >= 3), "the walk hardly reached {what:?}:\n{}", seen.join("\n"));
    }
}
