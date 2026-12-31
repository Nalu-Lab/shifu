use super::*;
use crate::agent::{Kind, WaitRecord};
use crate::hook::{apply_event, parse_input};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn idle() -> Agent {
    Agent {
        name: "claude-p".into(), kind: Kind::Claude, command: "claude".into(), cwd: "/w".into(), created_at: 100, status: Status::Idle,
        status_since: 100, window_id: Some("@1".into()), pane_id: Some("%1".into()), session_id: Some("s1".into()), last_message: None,
        waiting_for: None, approval: None, model: None, effort: None, label: None, turn_done: false, silent: false, prompted: None,
        // Drawn before the first wait, so that two copies of one record give their waits the same ids.
        asleep: false, pending_work: false, rev: 0, wait: WaitRecord { epoch: "ab".into(), ..Default::default() }, earlier: Default::default(),
    }
}

/// A conversation and what has happened to it so far.
struct Chat {
    agent: Agent,
    clock: u64,
}

impl Chat {
    fn new() -> Chat {
        Chat { agent: idle(), clock: 1000 }
    }

    /// One hook of the conversation. Whatever it does to this field, it does to the rest of the record what it did before
    /// the field was there.
    fn hook(&mut self, event: &str, raw: Value, begun: Option<By>, ask_open: bool) -> &mut Chat {
        self.clock += 60;
        let mut raw = raw;
        if raw.get("session_id").is_none() { raw["session_id"] = json!(self.agent.session_id); }
        let raw = raw.to_string();
        let without = |agent: &Agent| Agent { earlier: Default::default(), ..agent.clone() };
        let mut next = apply_event(&self.agent, event, &HookInput { begun, ask_open, ..parse_input(&raw) }, self.clock);
        assert_eq!(without(&next), without(&apply_event(&without(&self.agent), event, &parse_input(&raw), self.clock)), "{event} {raw}");
        // As `hook::handle` counts it.
        next.wait.person += u64::from(begun == Some(By::Person));
        let written: Agent = serde_json::from_str(&serde_json::to_string(&next).unwrap()).unwrap();
        assert_eq!(written, next);
        self.agent = next;
        self
    }

    fn event(&mut self, event: &str, raw: Value) -> &mut Chat {
        self.hook(event, raw, None, false)
    }

    fn prompt(&mut self, by: By) -> &mut Chat {
        self.hook("UserPromptSubmit", json!({"prompt": "go on"}), Some(by), false)
    }

    /// The turn ends on `line`.
    fn stop(&mut self, line: &str) -> &mut Chat {
        self.event("Stop", json!({"last_assistant_message": format!("Some words first.\n\n{line}")}))
    }

    /// A turn that `by` began, with some work in it, which ends on `line`.
    fn turn(&mut self, by: By, line: &str) -> &mut Chat {
        self.prompt(by).tool("PreToolUse").tool("PostToolUse").stop(line)
    }

    fn tool(&mut self, event: &str) -> &mut Chat {
        self.event(event, json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}))
    }

    /// `event` of a sub-agent's own tool.
    fn sub(&mut self, event: &str) -> &mut Chat {
        self.event(event, json!({"tool_name": "Bash", "tool_input": {"command": "rm x"}, "agent_id": "sub-1"}))
    }

    /// As `app_session::close_idle` puts it to sleep.
    fn sleep(&mut self) -> &mut Chat {
        self.agent = Agent { status: Status::Exited, asleep: true, turn_done: false, ..self.agent.clone() };
        self
    }

    fn wake(&mut self) -> &mut Chat {
        self.agent = Agent { asleep: false, ..self.agent.relaunching(Status::Starting, false) };
        self.event("SessionStart", json!({"source": "resume"}))
    }

    /// What its row says was asked earlier.
    fn says(&self) -> Option<&str> {
        self.agent.earlier.shown().map(|question| question.text.as_str())
    }
}

#[test]
fn a_question_that_a_later_turn_covered_is_said_until_the_person_writes() {
    for by in [By::Program, By::Message, By::Asker] {
        let mut chat = Chat::new();
        chat.turn(By::Person, "Merge it?");
        assert_eq!((chat.says(), chat.agent.waiting_for.as_deref()), (None, Some("Merge it?")), "it still waits on that question");
        let (id, at) = (chat.agent.wait.current.clone().unwrap().id, chat.clock);
        assert_eq!(chat.prompt(by).says(), Some("Merge it?"), "{by:?}");
        assert_eq!(chat.agent.earlier.shown().map(|q| (q.id.as_str(), q.at)), Some((id.as_str(), at)));
        // Whatever comes then, as long as the person writes nothing.
        assert_eq!(chat.tool("PreToolUse").says(), Some("Merge it?"));
        assert_eq!(chat.event("PermissionRequest", json!({"tool_name": "Bash", "tool_input": {"command": "git push"}})).says(), Some("Merge it?"));
        assert_eq!(chat.event("PostToolUse", json!({"tool_name": "Bash", "tool_input": {"command": "git push"}})).says(), Some("Merge it?"));
        assert_eq!(chat.stop("The build is green.").says(), Some("Merge it?"));
        assert_eq!(chat.turn(By::Program, "Still green.").turn(By::Message, "Noted.").says(), Some("Merge it?"));
        assert_eq!(chat.prompt(By::Program).event("StopFailure", json!({"last_assistant_message": "Rate limited. Try later?"})).says(), Some("Merge it?"));
        // Theirs: written, or an answer they gave in Shifu.
        for written in [By::Person, By::Answer] {
            let mut answered = Chat { agent: chat.agent.clone(), clock: chat.clock };
            assert_eq!(answered.prompt(written).says(), None, "{by:?} {written:?}");
            assert_eq!(answered.stop("Merged.").turn(By::Program, "Green.").says(), None, "it does not come back");
        }
    }
    // Written at once, it was never covered.
    assert_eq!(Chat::new().turn(By::Person, "Merge it?").turn(By::Person, "Merged.").turn(By::Program, "Green.").says(), None);
}

#[test]
fn only_a_question_to_the_person_is_kept() {
    let says = |chat: &Chat| chat.says().map(str::to_string);
    // The turn that asked was another conversation's `shifu ask`, whether the person ever wrote there or not.
    let led = || { let mut chat = Chat::new(); chat.turn(By::Person, "On it."); chat };
    for start in [Chat::new, led] {
        assert_eq!(says(start().turn(By::Asker, "Which branch do you mean?").prompt(By::Program)), None);
        // So it was when something was told on the way, and once another conversation asked in the person's turn.
        for told in [By::Program, By::Message] {
            assert_eq!(says(start().prompt(By::Asker).prompt(told).stop("Which branch?").prompt(By::Program)), None, "{told:?}");
        }
        assert_eq!(says(start().prompt(By::Person).prompt(By::Asker).stop("Which branch?").prompt(By::Program)), None);
        // A turn of the agent's own after it is not.
        assert_eq!(says(start().turn(By::Asker, "Started it.").turn(By::Program, "It failed. Try again?").prompt(By::Program)), Some("It failed. Try again?".into()));
    }
    // Asked with `shifu ask --you` as well, in its last line or without one.
    for raw in [json!({"last_assistant_message": "I asked you in Shifu: merge it?"}), json!({"last_assistant_message": null})] {
        let mut chat = Chat::new();
        chat.prompt(By::Person).hook("Stop", raw, None, true);
        assert_eq!(says(chat.prompt(By::Program)), None);
    }
    // A sub-agent's last line, and one that asks nothing.
    let mut chat = Chat::new();
    chat.prompt(By::Person).event("Stop", json!({"last_assistant_message": "Which file?", "agent_id": "sub-1"}));
    assert_eq!(says(chat.stop("Done.").prompt(By::Program)), None);
}

/// `shifu tell`, a report back, work handed over or a note of Shifu's own only tells something: nobody there gets the reply.
#[test]
fn a_question_that_ends_a_turn_a_message_began_is_to_the_person_who_has_written_there() {
    // A lead that a worker reports to. What it asks takes the place of what it asked before.
    let mut lead = Chat::new();
    lead.turn(By::Person, "Shall I start with the tests?").turn(By::Message, "The report is in. Shall I merge it?");
    assert_eq!((lead.says(), lead.agent.asks_person()), (None, true), "it waits on the newer one");
    for by in [By::Message, By::Asker, By::Program] {
        assert_eq!(lead.prompt(by).says(), Some("The report is in. Shall I merge it?"), "{by:?}");
        lead.stop("Noted.");
    }
    // They wrote before a /clear, a sleep or in the very turn it came into.
    assert_eq!(lead.event("SessionStart", json!({"source": "clear"})).says(), None);
    assert_eq!(lead.turn(By::Message, "Shall I tag it?").sleep().wake().prompt(By::Message).says(), Some("Shall I tag it?"));
    assert_eq!(Chat::new().prompt(By::Person).prompt(By::Message).stop("Which one first?").prompt(By::Message).says(), Some("Which one first?"));
    // A helper that only other conversations talk to: nobody to ask, until the person writes there.
    let mut helper = Chat::new();
    assert_eq!(helper.turn(By::Message, "Which branch do you mean?").turn(By::Message, "Done. Anything else?").prompt(By::Program).says(), None);
    assert_eq!(helper.stop("Done.").turn(By::Person, "Yes.").turn(By::Message, "Shall I merge it?").prompt(By::Message).says(), Some("Shall I merge it?"));
}

#[test]
fn a_newer_closing_question_to_the_person_takes_its_place() {
    let mut chat = Chat::new();
    chat.turn(By::Person, "Merge it?").turn(By::Program, "It is green now. Shall I tag it?");
    assert_eq!((chat.says(), chat.agent.asks_person()), (None, true), "the row waits on the newer one");
    assert_eq!(chat.prompt(By::Program).says(), Some("It is green now. Shall I tag it?"));
    // One asked of another conversation does not.
    assert_eq!(chat.stop("Noted.").turn(By::Asker, "Which tag do you mean?").says(), Some("It is green now. Shall I tag it?"));
    // One asked with `shifu ask --you` too is shown by itself.
    chat.prompt(By::Program).hook("Stop", json!({"last_assistant_message": "Which tag?"}), None, true);
    assert_eq!(chat.says(), None);
    assert_eq!(chat.prompt(By::Program).says(), None);
}

#[test]
fn a_turn_that_nothing_says_who_began_counts_as_the_persons() {
    let covered = || { let mut chat = Chat::new(); chat.turn(By::Person, "Merge it?").turn(By::Program, "Green."); chat };
    assert_eq!(covered().says(), Some("Merge it?"));
    // A prompt that says nothing of itself, and turns no prompt was told of.
    assert_eq!(covered().event("UserPromptSubmit", json!({})).says(), None);
    assert_eq!(covered().event("PreInvocation", json!({})).says(), None);
    assert_eq!(covered().tool("PreToolUse").says(), None);
    assert_eq!(covered().stop("Another turn is over.").says(), None);
    assert_eq!(covered().sleep().wake().tool("PreToolUse").says(), None);
    // Also of a question that nothing had covered yet, and while a sub-agent's approval hid that the turn was over.
    assert_eq!(Chat::new().turn(By::Person, "Merge it?").tool("PreToolUse").prompt(By::Program).says(), None);
    let mut chat = Chat::new();
    chat.turn(By::Person, "Merge it?").sub("PermissionRequest").sub("PostToolUse");
    assert_eq!((chat.agent.status, chat.says()), (Status::Running, None));
    let mut told = Chat { agent: chat.agent.clone(), clock: chat.clock };
    assert_eq!(told.prompt(By::Program).says(), Some("Merge it?"), "the sub-agent's tool began no turn");
    let mut worked = Chat { agent: chat.agent.clone(), clock: chat.clock };
    assert_eq!(worked.tool("PreToolUse").prompt(By::Program).says(), None);
    assert_eq!(chat.stop("Done by itself.").prompt(By::Program).says(), None);
    // The end of a turn told a second time is no turn.
    let mut twice = Chat::new();
    twice.turn(By::Person, "Merge it?").stop("Merge it?").event("Interrupt", json!({}));
    assert_eq!(twice.prompt(By::Program).stop("Green.").stop("Green.").says(), Some("Merge it?"));
}

#[test]
fn a_new_session_drops_it_and_a_sleep_a_wake_a_compaction_or_an_end_does_not() {
    for covered in [false, true] {
        let start = || { let mut chat = Chat::new(); chat.turn(By::Person, "Merge it?"); if covered { chat.turn(By::Program, "Green."); } chat };
        let after = |chat: &mut Chat| chat.prompt(By::Program).says().map(str::to_string);
        let kept = Some("Merge it?".to_string());
        assert_eq!(after(start().sleep()), kept, "asleep");
        assert_eq!(after(start().sleep().wake()), kept, "woken");
        assert_eq!(after(start().sleep().event("SessionEnd", json!({})).wake().event("SessionStart", json!({"source": "compact"}))), kept, "compacted");
        assert_eq!(after(start().event("SessionEnd", json!({}))), kept, "ended");
        assert_eq!(after(start().event("SessionEnd", json!({"session_id": "s0"}))), kept, "the end of a session it has left");
        for source in ["clear", "new", "fork"] {
            assert_eq!(after(start().event("SessionStart", json!({"source": source}))), None, "{source}");
        }
        assert_eq!(after(start().event("SessionEnd", json!({})).event("SessionStart", json!({"source": "startup", "session_id": "s2"}))), None, "another session");
        // Told of first by its prompt.
        assert_eq!(start().hook("UserPromptSubmit", json!({"session_id": "s2"}), Some(By::Program), false).says(), None);
        // A relaunch that opens a new conversation.
        let anew = start().agent.relaunching(Status::Starting, true);
        assert!(anew.earlier.is_empty());
    }
}

#[test]
fn it_is_dismissed_as_the_question_the_row_showed_and_as_no_other() {
    let mut chat = Chat::new();
    chat.turn(By::Person, "Merge it?");
    let first = chat.agent.wait.current.clone().unwrap().id;
    assert_eq!(dismissed(&chat.agent, &first), None, "the conversation still waits on it");
    chat.prompt(By::Program);
    let gone = dismissed(&chat.agent, &first).unwrap();
    assert_eq!(gone.earlier.shown(), None);
    assert_eq!(Agent { earlier: Default::default(), ..gone.clone() }, Agent { earlier: Default::default(), ..chat.agent.clone() }, "nothing else changes");
    assert_eq!(dismissed(&gone, &first), None);
    let mut later = Chat { agent: gone, clock: chat.clock };
    assert_eq!(later.stop("Green.").turn(By::Program, "Still green.").says(), None, "it does not come back");
    // A press that comes late does not take the newer one.
    chat.stop("Shall I tag it?").prompt(By::Program);
    assert_eq!((dismissed(&chat.agent, &first), chat.says()), (None, Some("Shall I tag it?")));
}

#[test]
fn a_record_from_before_it_reads_and_stays_as_it_was() {
    let mut chat = Chat::new();
    chat.turn(By::Person, "All done.");
    let text = serde_json::to_string(&chat.agent).unwrap();
    assert!(!text.contains("earlier"), "nothing to keep, nothing written: {text}");
    assert_eq!(serde_json::from_str::<Agent>(&text).unwrap(), chat.agent);
    // The line is bounded as the wait's own is, and no more of the reply is kept.
    let long = format!("{}?", "word ".repeat(400));
    chat.turn(By::Person, &long).prompt(By::Program);
    let kept = chat.says().unwrap();
    assert_eq!(kept.chars().count(), 1000);
    assert!(kept.ends_with("word ?") && !serde_json::to_string(&chat.agent.earlier).unwrap().contains("Some words first."));
}

/// SplitMix64: the same walk on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn of<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// What has happened to the conversation, as the walk did it. The rule is read off this alone, never off the record.
#[derive(Clone, Debug)]
enum Fact {
    /// A prompt, and whether a turn was going on.
    Prompt { by: Option<By>, within: bool },
    /// A turn went on after its end, or began, with no prompt.
    Untold,
    /// A turn ended on this question. `ask`: one of `shifu ask --you` was open.
    Asked { line: String, ask: bool },
    /// The person dismissed what the row said.
    Dismissed,
    /// A new session, or a write by an earlier version, which leaves the field out.
    Forgotten,
}

/// The question the rule says the row says, from all that happened.
fn due(facts: &[Fact]) -> Option<String> {
    let start = facts.iter().rposition(|fact| matches!(fact, Fact::Forgotten)).map_or(0, |at| at + 1);
    // A new session or an earlier version forgets no prompt of theirs.
    let wrote = |before: usize| facts[..before].iter().any(|fact| matches!(fact, Fact::Prompt { by: Some(By::Person), .. }));
    // Whether the turn that `at` is in was another's: by the prompts before it, from the last one that began a turn.
    let others = |at: usize| {
        let turn = &facts[start..at];
        let began = turn.iter().rposition(|fact| matches!(fact, Fact::Untold | Fact::Prompt { within: false, .. })).unwrap_or(0);
        turn.iter().enumerate().skip(began).fold(false, |others, (i, fact)| match fact {
            Fact::Prompt { by: Some(By::Asker), .. } => true,
            Fact::Prompt { by: Some(By::Message), within } => (others && *within) || !wrote(start + i),
            Fact::Prompt { by: Some(By::Program), within } => others && *within,
            Fact::Prompt { .. } | Fact::Untold => false,
            _ => others,
        })
    };
    let last = (start..facts.len()).rev().find(|&at| matches!(facts[at], Fact::Asked { .. }) && !others(at))?;
    let Fact::Asked { line, ask: false } = &facts[last] else { return None };
    let since = &facts[last + 1..];
    let settled = since.iter().any(|fact| match fact {
        Fact::Prompt { by, .. } => !matches!(by, Some(By::Program | By::Message | By::Asker)),
        Fact::Untold | Fact::Dismissed => true,
        _ => false,
    });
    let covered = since.iter().any(|fact| matches!(fact, Fact::Prompt { .. }));
    (covered && !settled).then(|| line.clone())
}

/// The rule after every step of a random walk over what the person, the agent and the other conversations can do.
#[test]
fn seeded_random_walk_the_row_says_the_covered_question_and_nothing_else() {
    let mut reached: BTreeMap<&str, usize> = BTreeMap::new();
    let (rounds, steps) = (400, 120);
    for round in 0..rounds {
        let mut random = Random(round);
        let mut chat = Chat::new();
        let mut facts: Vec<Fact> = Vec::new();
        let (mut n, mut sessions) = (0, 1);
        // What the last prompt was, for the counts.
        let mut began: Option<By> = None;
        let mut ids: Vec<String> = Vec::new();
        // Nobody but other conversations writes to a helper.
        let helper = round % 3 == 0;
        let mut wrote = false;
        // The last turn ended on a question of its own, and a message had begun it.
        let mut asked_after_message = false;
        for step in 0..steps {
            let before = chat.says().map(str::to_string);
            let mut note = |what: &'static str, when: bool| if when { *reached.entry(what).or_default() += 1; };
            let status = chat.agent.status;
            let working = status == Status::Running;
            // What a conversation does by itself only while its turn, and not a sub-agent's tool, is seen to be over.
            let over = matches!(status, Status::Idle | Status::Starting | Status::Exited)
                || (status == Status::NeedsReply && chat.agent.wait.current.as_ref().is_none_or(|wait| is_turn(wait.kind)));
            let did = match random.below(if working { 14 } else { 11 }) {
                0..=2 => {
                    let by = random.of(&[Some(By::Program), Some(By::Program), Some(By::Message), Some(By::Message), Some(By::Message), Some(By::Asker), Some(By::Person), Some(By::Answer), None]);
                    if helper && by == Some(By::Person) { continue }
                    wrote |= by == Some(By::Person);
                    began = by;
                    let by_message = std::mem::take(&mut asked_after_message);
                    // A turn whose end was not told of can be going on for all Shifu knows.
                    facts.push(Fact::Prompt { by, within: working });
                    chat.hook("UserPromptSubmit", json!({"prompt": "go on"}), by, false);
                    note("a notice covered it", before.is_none() && chat.says().is_some() && by == Some(By::Program));
                    note("a message covered it", before.is_none() && chat.says().is_some() && by == Some(By::Message));
                    note("a shifu ask covered it", before.is_none() && chat.says().is_some() && by == Some(By::Asker));
                    note("kept from a turn a message began", before.is_none() && chat.says().is_some() && by_message);
                    note("stays through a later turn", before.is_some() && chat.says().is_some());
                    note("the person wrote", before.is_some() && by == Some(By::Person));
                    note("the person answered in Shifu", before.is_some() && by == Some(By::Answer));
                    note("nobody can tell who wrote", before.is_some() && by.is_none());
                    format!("prompt by {by:?}")
                }
                3 => {
                    // Something of the conversation's own with no prompt before it.
                    if !over { continue }
                    facts.push(Fact::Untold);
                    note("a turn with no prompt began", before.is_some());
                    chat.tool("PreToolUse");
                    "a turn no prompt told of".into()
                }
                4 => {
                    chat.sub("PreToolUse").sub("PostToolUse").event("Stop", json!({"last_assistant_message": "Which file?", "agent_id": "sub-1"}));
                    "a sub-agent".into()
                }
                5 => {
                    let Some(id) = chat.agent.earlier.shown().map(|question| question.id.clone()) else { continue };
                    if let Some(late) = ids.iter().rev().find(|late| **late != id) {
                        note("a late press on an older question", true);
                        assert_eq!(dismissed(&chat.agent, late), None);
                    }
                    chat.agent = dismissed(&chat.agent, &id).unwrap();
                    facts.push(Fact::Dismissed);
                    note("dismissed", true);
                    "dismissed".into()
                }
                6 => {
                    if status != Status::NeedsReply { continue }
                    chat.sleep();
                    note("asleep", before.is_some());
                    if random.below(2) == 0 { chat.event("SessionEnd", json!({})); }
                    "slept".into()
                }
                7 => {
                    if status != Status::Exited { continue }
                    chat.wake();
                    note("woken", before.is_some());
                    "woke".into()
                }
                8 => {
                    if random.below(2) == 0 {
                        chat.event("SessionEnd", json!({}));
                        note("ended", before.is_some());
                        "ended".into()
                    } else {
                        chat.event("SessionStart", json!({"source": "compact"}));
                        note("compacted", before.is_some());
                        "compacted".into()
                    }
                }
                9 => {
                    if random.below(3) != 0 { continue }
                    facts.push(Fact::Forgotten);
                    note("forgotten", before.is_some());
                    if random.below(2) == 0 {
                        sessions += 1;
                        chat.event("SessionEnd", json!({})).event("SessionStart", json!({"source": "clear", "session_id": format!("s{sessions}")}));
                        "/clear".into()
                    } else {
                        let mut record = serde_json::to_value(&chat.agent).unwrap();
                        record.as_object_mut().unwrap().remove("earlier");
                        chat.agent = serde_json::from_value(record).unwrap();
                        "written by an earlier version".into()
                    }
                }
                10 => {
                    if !working { continue }
                    let call = json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Which one?"}]}});
                    chat.event("PreToolUse", call.clone());
                    note("beside a menu", chat.says().is_some());
                    chat.event("PostToolUse", call);
                    "a menu, answered".into()
                }
                11 => {
                    chat.tool("PermissionRequest");
                    note("beside an approval", chat.says().is_some());
                    chat.tool("PostToolUse");
                    "an approval, given".into()
                }
                _ => {
                    n += 1;
                    let (line, ask) = (random.of(&["Question", "Question", "Statement"]), random.below(5) == 0);
                    let line = if line == "Question" { format!("Question {n}?") } else { format!("Statement {n}.") };
                    let asks = line.ends_with('?');
                    if asks { facts.push(Fact::Asked { line: line.clone(), ask }); }
                    chat.hook("Stop", json!({"last_assistant_message": line}), None, asks && ask);
                    asked_after_message = asks && !ask && began == Some(By::Message);
                    note("a helper asked after a message", asked_after_message && !wrote);
                    note("asked by a shifu ask", asks && !ask && began == Some(By::Asker));
                    if asks { ids.push(chat.agent.wait.current.clone().unwrap().id); }
                    note("beside a finished turn", !asks && chat.says().is_some());
                    note("beside a question to another conversation", asks && chat.says().is_some());
                    note("a newer question took its place", before.is_some() && asks && chat.says().is_none());
                    format!("ended on {line} ask={ask}")
                }
            };
            assert_eq!(chat.says().map(str::to_string), due(&facts), "round {round}, step {step}: {did}\n{facts:#?}\n{:#?}", chat.agent);
            // Never the question the row already says as its wait.
            let waits_on = chat.agent.wait.current.as_ref().map(|wait| wait.id.as_str());
            assert!(chat.agent.earlier.shown().is_none_or(|question| Some(question.id.as_str()) != waits_on));
        }
    }
    let seen: Vec<String> = reached.iter().map(|(what, times)| format!("{times:6}  {what}")).collect();
    println!("kept question walk: {} steps, {} kinds of state\n{}", rounds as usize * steps, reached.len(), seen.join("\n"));
    assert_eq!(reached.len(), 23, "{}", seen.join("\n"));
    assert!(reached.values().all(|times| *times >= 10), "{}", seen.join("\n"));
}
