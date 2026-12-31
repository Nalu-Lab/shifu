//! Restore the real agent record through the shared lifecycle, with only tmux replaced.

mod common;

use shifu::{actions::{self, Action}, agent::{self, Agent, Kind}, app_session::{self, Config}, status::Status, tmux::Tmux};
use std::{fs, io::Write, path::Path, process::{Command, Stdio}};

const NAME: &str = "codex-restore";

fn hook(home: &Path, event: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["hook", "codex", event])
        .env("SHIFU_HOME", home).env("SHIFU_ID", NAME)
        .env_remove("TMUX").env_remove("TMUX_PANE")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(br#"{"session_id":"saved-conversation","tool_name":"Bash","last_assistant_message":"Finished"}"#).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
}

fn fixture(scenario: &str) {
    if scenario.starts_with("asleep-tell") { return asleep_fixture(scenario); }
    let home = agent::shifu_home();
    fs::create_dir_all(home.join("agents")).unwrap();
    let record = Agent {
        name: NAME.into(), kind: if scenario == "claude" { Kind::Claude } else { Kind::Codex },
        command: if scenario == "claude" { "claude" } else { "codex" }.into(),
        cwd: home.to_string_lossy().into(), created_at: 100,
        status: Status::Exited, status_since: 100,
        pane_id: Some("%old".into()), window_id: Some("@old".into()),
        session_id: if scenario == "fresh" { None } else { Some("saved-conversation".into()) },
        last_message: Some("Previous work finished".into()),
        waiting_for: None, approval: None,
        model: Some("test-model".into()), effort: Some("high".into()), label: Some("Keep my label".into()), turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    agent::save(&record).unwrap();
    // As saved: every save raises the record's revision.
    let record = agent::load(NAME).unwrap().unwrap();
    let config = Config {
        home: home.clone(), socket: "isolated-test".into(),
        shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None,
    };
    let outcome = app_session::resume_agent(&config, NAME);
    if scenario == "active" {
        assert!(outcome.unwrap_err().contains("still running"));
        assert_eq!(agent::load(NAME).unwrap().unwrap(), record);
        assert!(!home.join("launch.txt").exists());
        return;
    }
    if scenario.starts_with("fail-") {
        assert!(outcome.is_err());
        let failed = agent::load(NAME).unwrap().unwrap();
        assert_eq!(failed.effective_status(&Default::default()), Status::Exited);
        assert_eq!(failed.session_id, record.session_id);
        assert_eq!(failed.last_message, record.last_message);
        return;
    }
    outcome.unwrap();
    let restored = agent::load(NAME).unwrap().unwrap();
    let expected = match scenario {
        "prompt-new" | "prompt-dead" => Status::Running,
        "fresh" | "claude" => Status::Starting,
        _ => Status::Idle,
    };
    assert_eq!(restored.status, expected, "restore without SessionStart: {scenario}");
    assert!(restored.status_since > record.status_since);
    assert_eq!(restored.session_id, record.session_id);
    assert_eq!(restored.last_message, record.last_message);
    assert_eq!(restored.created_at, record.created_at);
    assert_eq!(restored.label, record.label);
    assert_eq!(restored.model, record.model);
    assert_eq!(restored.effort, record.effort);
    assert_eq!(restored.pane_id.as_deref(), Some(if scenario.ends_with("dead") { "%old" } else { "%new" }));
    let launch = fs::read_to_string(home.join("launch.txt")).unwrap();
    if scenario != "fresh" { assert!(launch.contains("saved-conversation")); }
    assert!(launch.contains("test-model"));

    if scenario == "claude" { return; }
    // A missed startup/prompt callback must not mask actual tool activity either.
    hook(&home, "PostToolUse");
    assert_eq!(agent::load(NAME).unwrap().unwrap().status, Status::Running);
    hook(&home, "Stop");
    let completed = agent::load(NAME).unwrap().unwrap();
    assert_eq!(completed.status, Status::NeedsReply);
    assert_eq!(completed.last_message.as_deref(), Some("Finished"));
    hook(&home, "SessionStart");
    assert_eq!(agent::load(NAME).unwrap().unwrap().status, Status::NeedsReply);
    hook(&home, "UserPromptSubmit");
    assert_eq!(agent::load(NAME).unwrap().unwrap().status, Status::Running);
    hook(&home, "SessionStart");
    assert_eq!(agent::load(NAME).unwrap().unwrap().status, Status::Running);
}

/// A conversation Shifu put to sleep (#361): a message to it wakes it into the same conversation and is queued for
/// it, instead of failing because it has ended. One that has merely ended is not woken.
fn asleep_fixture(scenario: &str) {
    let home = agent::shifu_home();
    fs::create_dir_all(home.join("agents")).unwrap();
    let record = Agent {
        name: NAME.into(), kind: Kind::Codex, command: "codex".into(), cwd: home.to_string_lossy().into(), created_at: 100,
        status: Status::Exited, status_since: 100, pane_id: Some("%old".into()), window_id: Some("@old".into()),
        session_id: Some("saved-conversation".into()), last_message: Some("Done".into()), waiting_for: None, approval: None,
        model: None, effort: None, label: None, turn_done: false, silent: false, prompted: Some(true), asleep: true, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    agent::save(&Agent { name: "codex-ended".into(), asleep: false, ..record.clone() }).unwrap();
    agent::save(&record).unwrap();
    let tell = |to: &str| Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["tell", to, "--queue", "--id", &format!("wake-{to}"), "are you there?"])
        .env("SHIFU_TEST_PARENT", std::process::id().to_string()).env_remove("SHIFU_ID").output().unwrap();
    let ended = tell("codex-ended");
    assert!(!home.join("launch.txt").exists(), "woke one that had only ended: {}", String::from_utf8_lossy(&ended.stderr));
    if scenario == "asleep-tell-fail" {
        // The wake's launch fails: still asleep, so the next message tries again.
        assert!(!tell(NAME).status.success());
        let failed = agent::load(NAME).unwrap().unwrap();
        assert_eq!((failed.status, failed.asleep, failed.session_id.as_deref()), (Status::Exited, true, Some("saved-conversation")));
        fs::remove_file(home.join("launch.txt")).unwrap();
        assert!(!tell(NAME).status.success());
        assert!(home.join("launch.txt").exists(), "tried to wake it again");
        // Each failed wake is in the sleep log (#513), with why; the one that had only ended was never woken.
        let log = shifu::sleep_log::entries(&home);
        assert_eq!(log.iter().map(|e| (e.event, e.name.as_str())).collect::<Vec<_>>(),
            [(shifu::sleep_log::Event::WakeFailed, NAME), (shifu::sleep_log::Event::WakeFailed, NAME)], "{log:?}");
        assert!(log.iter().all(|e| !e.reason.is_empty()), "{log:?}");
        return;
    }
    let out = tell(NAME);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let launch = fs::read_to_string(home.join("launch.txt")).unwrap();
    assert!(launch.contains("saved-conversation"), "{launch}");
    let woken = agent::load(NAME).unwrap().unwrap();
    assert!(!woken.asleep && woken.status != Status::Exited, "{woken:?}");
    // The wake is in the sleep log (#513); the one that had only ended was never woken.
    let log = shifu::sleep_log::entries(&home);
    assert_eq!(log.iter().map(|e| (e.event, e.name.as_str(), e.reason.as_str())).collect::<Vec<_>>(),
        [(shifu::sleep_log::Event::Woke, NAME, "")], "{log:?}");
    let queued = fs::read_dir(home.join(format!("inbox/{NAME}"))).unwrap().filter_map(|e| e.ok())
        .any(|e| fs::read_to_string(e.path()).is_ok_and(|t| t.contains("are you there?")));
    assert!(queued, "the message is queued for it");
}

/// The tmux server is gone (a restart of the Mac): every record still names a pane of the old server.
fn lost_server_fixture(scenario: &str) {
    let home = agent::shifu_home();
    fs::create_dir_all(home.join("agents")).unwrap();
    let record = |name: &str, kind: Kind, pane: &str, status: Status, since: u64, session: Option<&str>| Agent {
        name: name.into(), kind, command: kind.as_str().into(), cwd: home.to_string_lossy().into(), created_at: 100,
        status, status_since: since, pane_id: Some(pane.into()), window_id: Some("@old".into()),
        session_id: session.map(Into::into), last_message: Some("Previous work finished".into()), waiting_for: None, approval: None,
        model: None, effort: None, label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    // Made by this version (`prompted` known) and never given a turn, or given one whose hook named no session.
    let untouched = |name: &str, kind: Kind, pane: &str| Agent { last_message: None, prompted: Some(false), ..record(name, kind, pane, Status::Starting, 100, None) };
    for agent in [
        record("claude-recent", Kind::Claude, "%1", Status::NeedsReply, 300, Some("claude-conversation")),
        record("codex-older", Kind::Codex, "%2", Status::Idle, 200, Some("codex-conversation")),
        record("codebuddy-unsaved", Kind::CodeBuddy, "%5", Status::Starting, 100, None),
        untouched("codex-untouched", Kind::Codex, "%3"),
        untouched("opencode-untouched", Kind::OpenCode, "%4"),
        untouched("codex-prompted", Kind::Codex, "%6"),
    ] { agent::save(&agent).unwrap(); }
    // opencode's startup hook names no session and makes it idle; Codex's prompt hook here names none either.
    hook_as(&home, "opencode-untouched", "opencode", "SessionStart", "{}");
    hook_as(&home, "codex-prompted", "codex", "UserPromptSubmit", "{}");
    let opened = agent::load("opencode-untouched").unwrap().unwrap();
    assert_eq!((opened.status, opened.prompted), (Status::Idle, Some(false)));
    assert_eq!(agent::load("codex-prompted").unwrap().unwrap().prompted, Some(true));
    let config = Config {
        home: home.clone(), socket: "isolated-test".into(),
        shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None,
    };
    let load = |name: &str| agent::load(name).unwrap().unwrap();
    let outcome = app_session::resume_agent(&config, "claude-recent");
    // The new server numbers its panes from %0 again: an old id may now be another agent's pane.
    let reused = std::collections::HashMap::from([
        ("%1".to_string(), agent::PaneInfo { dead: false, window_id: "@1".into(), index: 0 }),
        ("%2".to_string(), agent::PaneInfo { dead: false, window_id: "@2".into(), index: 0 }),
        ("%5".to_string(), agent::PaneInfo { dead: false, window_id: "@5".into(), index: 0 }),
    ]);
    for name in ["codex-older", "codebuddy-unsaved", "codex-untouched", "opencode-untouched", "codex-prompted"] {
        let lost = load(name);
        assert_eq!((lost.pane_id.as_deref(), lost.effective_status(&reused)), (None, Status::Exited), "{name}");
    }
    assert_eq!(load("codex-older").session_id.as_deref(), Some("codex-conversation"));
    if scenario == "server-gone-launch-fails" {
        assert!(outcome.is_err());
        let failed = load("claude-recent");
        assert_eq!((failed.pane_id.as_deref(), failed.effective_status(&reused)), (None, Status::Exited));
        assert_eq!(failed.session_id.as_deref(), Some("claude-conversation"));
        return;
    }
    outcome.unwrap();
    assert_eq!(load("claude-recent").pane_id.as_deref(), Some("%new"));
    assert!(fs::read_to_string(home.join("launch.txt")).unwrap().contains("claude-conversation"));
    app_session::resume_agent(&config, "codex-older").unwrap();
    assert_eq!((load("codex-older").pane_id.as_deref(), load("codex-older").status), (Some("%new"), Status::Idle));
    assert!(fs::read_to_string(home.join("launch.txt")).unwrap().contains("codex-conversation"));

    // Never given a turn: opened again, each starts as new instead of taking the folder's latest conversation (#313).
    let launched = |name: &str| {
        app_session::resume_agent(&config, name).unwrap();
        fs::read_to_string(home.join("launch.txt")).unwrap()
    };
    let codex = launched("codex-untouched");
    assert!(!codex.contains("'resume'") && !codex.contains("--last"), "{codex}");
    let opencode = launched("opencode-untouched");
    assert!(!opencode.contains("--continue"), "{opencode}");
    assert_eq!(load("codex-untouched").prompted, Some(false));
    // Given a turn without an id: resumed, and still after that resume exits before any hook (a second retry).
    for attempt in 1..=2 {
        let codex = launched("codex-prompted");
        assert!(codex.contains("'resume'") && codex.contains("'--last'"), "attempt {attempt}: {codex}");
        assert_eq!((load("codex-prompted").status, load("codex-prompted").prompted), (Status::Starting, Some(true)));
    }
}

/// The real `shifu hook <agent> <event>` as the agent `name` sends it, `input` on stdin.
fn hook_as(home: &Path, name: &str, agent: &str, event: &str, input: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["hook", agent, event])
        .env("SHIFU_HOME", home).env("SHIFU_ID", name)
        .env_remove("TMUX").env_remove("TMUX_PANE")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// Which conversation a relaunch opens, decided on the record as it is when the relaunch starts (#313). `race-*`: a
/// prompt hook naming the conversation finishes while the relaunch asks tmux for its panes (the stub runs it there).
fn identity_fixture(scenario: &str) {
    let home = agent::shifu_home();
    fs::create_dir_all(home.join("agents")).unwrap();
    let config = Config {
        home: home.clone(), socket: "isolated-test".into(),
        shifu_bin: env!("CARGO_BIN_EXE_shifu").into(), user_statusline: None,
    };
    let codex = |session: Option<&str>| Agent {
        name: NAME.into(), kind: Kind::Codex, command: "codex".into(), cwd: home.to_string_lossy().into(), created_at: 100,
        status: Status::Exited, status_since: 100, pane_id: Some("%old".into()), window_id: Some("@old".into()),
        session_id: session.map(Into::into), last_message: None, waiting_for: None, approval: None,
        model: None, effort: None, label: None, turn_done: false, silent: false, prompted: Some(false), asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    let load = || agent::load(NAME).unwrap().unwrap();
    let launch = || fs::read_to_string(home.join("launch.txt")).unwrap_or_default();
    match scenario {
        "race-new" | "race-fail-new" | "race-workbench-dead" => {
            agent::save(&codex(None)).unwrap();
            let outcome = if scenario == "race-workbench-dead" {
                actions::run(&Tmux::from_env(), env!("CARGO_BIN_EXE_shifu"), Action::Resume, NAME, "@old")
            } else {
                app_session::resume_agent(&config, NAME)
            };
            let after = load();
            // The hook's turn and conversation are kept, and they decided the launch.
            assert_eq!((after.prompted, after.session_id.as_deref()), (Some(true), Some("race-conversation")), "{scenario}");
            if scenario == "race-fail-new" {
                assert!(outcome.is_err());
                assert_eq!(after.effective_status(&Default::default()), Status::Exited);
                return;
            }
            outcome.unwrap();
            assert!(launch().contains("'resume'") && launch().contains("race-conversation"), "{scenario}: {}", launch());
        }
        "native-resume-new" => {
            // The user picked an earlier conversation in the agent's own resume menu, then quit before a prompt.
            agent::save(&Agent { kind: Kind::Claude, command: "claude".into(), status: Status::Starting, ..codex(None) }).unwrap();
            hook_as(&home, NAME, "claude", "SessionStart", r#"{"session_id":"picked-conversation","source":"resume"}"#);
            agent::save(&Agent { status: Status::Exited, ..load() }).unwrap();
            app_session::resume_agent(&config, NAME).unwrap();
            assert!(launch().contains("'--resume' 'picked-conversation'"), "{}", launch());
        }
        "fresh-forgets-new" => {
            // Started, named session A at startup, never prompted: opened again it starts fresh and forgets A.
            agent::save(&codex(Some("startup-a"))).unwrap();
            app_session::resume_agent(&config, NAME).unwrap();
            assert!(!launch().contains("'resume'"), "{}", launch());
            assert_eq!((load().session_id, load().prompted), (None, Some(false)));
            // The new process's prompt names no session: the next resume never reopens A.
            hook_as(&home, NAME, "codex", "UserPromptSubmit", "{}");
            agent::save(&Agent { status: Status::Exited, ..load() }).unwrap();
            app_session::resume_agent(&config, NAME).unwrap();
            assert!(launch().contains("'--last'") && !launch().contains("startup-a"), "{}", launch());
        }
        "pi-resume-new" | "pi-resume-workbench-dead" => {
            // In Pi the user picked an earlier session with /resume, then quit before a prompt; the extension sends
            // the reason as `source`. Reopened from the app or the workbench, it opens that session file (#315).
            agent::save(&Agent { kind: Kind::Pi, command: "pi".into(), status: Status::Starting, ..codex(None) }).unwrap();
            hook_as(&home, NAME, "pi", "SessionStart", r#"{"session_id":"/sessions/picked.jsonl","source":"resume"}"#);
            assert_eq!(load().prompted, Some(true));
            agent::save(&Agent { status: Status::Exited, ..load() }).unwrap();
            if scenario.contains("workbench") {
                actions::run(&Tmux::from_env(), env!("CARGO_BIN_EXE_shifu"), Action::Resume, NAME, "@old").unwrap();
            } else {
                app_session::resume_agent(&config, NAME).unwrap();
            }
            assert!(launch().contains("'--session' '/sessions/picked.jsonl'"), "{scenario}: {}", launch());
            assert_eq!(load().session_id.as_deref(), Some("/sessions/picked.jsonl"));
        }
        "retry-resume-new" => {
            // A prompted conversation's resume ended at launch; Retry repeats that resume by its id (#315).
            agent::save(&Agent { prompted: Some(true), ..codex(Some("kept-conversation")) }).unwrap();
            app_session::retry_agent(&config, NAME).unwrap();
            assert!(launch().contains("'resume'") && launch().contains("kept-conversation"), "{}", launch());
            assert_eq!((load().session_id.as_deref(), load().prompted), (Some("kept-conversation"), Some(true)));
        }
        "retry-old-new" => {
            // A record from before `prompted`, with no id, that ended at its launch: Retry still starts fresh.
            agent::save(&Agent { prompted: None, ..codex(None) }).unwrap();
            app_session::retry_agent(&config, NAME).unwrap();
            assert!(!launch().contains("'resume'"), "{}", launch());
        }
        "idfail-fresh-new" | "idfail-retry-new" | "idfail-workbench-dead" => {
            // tmux never starts the replacement: the identity the relaunch would have replaced stays.
            let (session, prompted) = if scenario == "idfail-fresh-new" { ("startup-a", Some(false)) } else { ("kept-conversation", Some(true)) };
            agent::save(&Agent { prompted, ..codex(Some(session)) }).unwrap();
            let outcome = match scenario {
                "idfail-retry-new" => app_session::retry_agent(&config, NAME),
                "idfail-workbench-dead" => actions::run(&Tmux::from_env(), env!("CARGO_BIN_EXE_shifu"), Action::Resume, NAME, "@old"),
                _ => app_session::resume_agent(&config, NAME),
            };
            assert!(outcome.is_err(), "{scenario}");
            let after = load();
            assert_eq!((after.session_id.as_deref(), after.prompted), (Some(session), prompted), "{scenario}");
            assert_eq!(after.effective_status(&Default::default()), Status::Exited, "{scenario}");
        }
        "idfail-hook-new" => {
            // A hook wrote while the failing launch ran: its newer update is what stays.
            agent::save(&codex(Some("startup-a"))).unwrap();
            assert!(app_session::resume_agent(&config, NAME).is_err());
            assert_eq!((load().session_id.as_deref(), load().prompted), (Some("newer-conversation"), Some(true)));
        }
        s if s.starts_with("late-") => {
            // tmux rejects the first launch while a hook lands (the stub runs it there); the second launch works.
            // Reconciled field by field: a newer id stays, otherwise the replaced one comes back; a turn stays.
            let (session, prompted) = if s.starts_with("late-resume") { ("kept-conversation", Some(true)) } else { ("startup-a", Some(false)) };
            agent::save(&Agent { prompted, ..codex(Some(session)) }).unwrap();
            let workbench = s.contains("workbench");
            let relaunch = || if workbench {
                actions::run(&Tmux::from_env(), env!("CARGO_BIN_EXE_shifu"), Action::Resume, NAME, "@old")
            } else {
                app_session::resume_agent(&config, NAME)
            };
            assert!(relaunch().is_err(), "{s}");
            let after = load();
            let expected = match s {
                _ if s.starts_with("late-prompt") => (Some("startup-a"), Some(true)),
                _ if s.starts_with("late-end") => (Some("startup-a"), Some(false)),
                _ if s.starts_with("late-newid") => (Some("newer-conversation"), Some(true)),
                _ => (Some("kept-conversation"), Some(true)),
            };
            assert_eq!((after.session_id.as_deref(), after.prompted), expected, "{s}");
            assert_eq!(after.effective_status(&Default::default()), Status::Exited, "{s}");
            // The next relaunch opens what is on record: the kept id when a turn is on record, never the folder's latest.
            relaunch().unwrap();
            let next = launch();
            match expected {
                (Some(id), Some(true)) => assert!(next.contains("'resume'") && next.contains(id), "{s}: {next}"),
                _ => assert!(!next.contains("'resume'"), "{s}: {next}"),
            }
            assert!(!next.contains("--last"), "{s}: {next}");
        }
        "retry-legacy-work-new" => {
            // From before `prompted`, no id, a reply on record: its resume (`--last`) ended at launch. Retry repeats
            // that resume, and writes no `prompted` (#315).
            agent::save(&Agent { prompted: None, last_message: Some("Done.".into()), ..codex(None) }).unwrap();
            app_session::retry_agent(&config, NAME).unwrap();
            assert!(launch().contains("'resume'") && launch().contains("'--last'"), "{}", launch());
            // The reply is the evidence of work: it is kept as a turn on record, never as `prompted=false`.
            assert_eq!(load().prompted, Some(true));
        }
        "legacy-turn-new" | "legacy-turn-workbench-dead" => {
            // As the CLI before `prompted` left a conversation after an ID-less `UserPromptSubmit` and then `Stop {}`:
            // a finished turn, no reply text, no session id, no `prompted` key. Written directly, since today's hook
            // would record the turn in `prompted` itself (#315).
            agent::save(&Agent { prompted: None, turn_done: true, status: Status::NeedsReply, ..codex(None) }).unwrap();
            let text = fs::read_to_string(home.join("agents").join(format!("{NAME}.json"))).unwrap();
            assert!(!text.contains("prompted") && text.contains("turn_done"), "{text}");
            agent::save(&Agent { status: Status::Exited, ..load() }).unwrap();
            let workbench = scenario.contains("workbench");
            let resume = || if workbench {
                actions::run(&Tmux::from_env(), env!("CARGO_BIN_EXE_shifu"), Action::Resume, NAME, "@old")
            } else {
                app_session::resume_agent(&config, NAME)
            };
            let latest = |step: &str| {
                let l = launch();
                assert!(l.contains("'resume'") && l.contains("'--last'"), "{scenario} {step}: {l}");
                let after = load();
                assert_eq!((after.prompted, after.turn_done), (Some(true), false), "{scenario} {step}");
                fs::remove_file(home.join("launch.txt")).unwrap();
            };
            // Resume; its process ends right away (no hook: the stub's pane is gone, or dead in place).
            resume().unwrap();
            latest("resume");
            // Retry from the desktop banner repeats that resume, and later resumes do too.
            app_session::retry_agent(&config, NAME).unwrap();
            latest("retry");
            resume().unwrap();
            latest("resume again");
        }
        _ => panic!("unknown scenario {scenario}"),
    }
}

#[test]
fn restored_sessions_and_activity_without_startup_callbacks() {
    // Re-exec with isolated environment instead of changing the test runner's environment.
    if let Ok(scenario) = std::env::var("SHIFU_TEST_RESTORE") {
        // Only in the home its parent issued it: refused, before anything is written, otherwise (a run by hand, say,
        // where `SHIFU_HOME` names the running Shifu's home).
        // SAFETY: getppid cannot fail.
        common::test_dir::issued(unsafe { libc::getppid() }).unwrap_or_else(|why| panic!("refusing to run: {why}"));
        if scenario.starts_with("server-") { lost_server_fixture(&scenario) }
        else if ["race-", "native-", "fresh-forgets", "retry-", "idfail-", "pi-", "late-", "legacy-turn"].iter().any(|p| scenario.starts_with(p)) { identity_fixture(&scenario) }
        else { fixture(&scenario) }
        return;
    }
    let pid = std::process::id();
    let root = common::test_dir::root().join(format!("shifu-restore-status-{pid}"));
    fs::create_dir_all(&root).unwrap();
    let tmux = root.join("tmux");
    common::write_script(&tmux, r#"#!/bin/sh
for last do :; done
case " $* " in
  *" display-message "*) printf '0 %s\n' "$SHIFU_TEST_PARENT";;
  *" list-panes "*)
    case "$SHIFU_TEST_RESTORE" in race-*)
      printf '{"session_id":"race-conversation"}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex UserPromptSubmit ;;
    esac
    case "$SHIFU_TEST_RESTORE" in
      *dead) printf '%%old 1 @old 0\n';;
      active) printf '%%old 0 @old 0\n';;
      asleep-tell) if [ -e "$SHIFU_HOME/launch.txt" ]; then printf '%%new 0 @new 0\n'; fi;;
    esac
    ;;
  *" new-session "*|*" respawn-pane "*)
    # Skip the macOS limit setup, then capture the command from the one-shot launcher.
    (eval "set -- $last"
     if [ "$1" = /bin/sh ] && [ "$4" = shifu-codex ]; then shift 4; fi
     if [ "$2" = _with-token ]; then
       rm -f "$SHIFU_HOME/launch-tokens/$3"
       printf '%s' "$4"
     else
       printf '%s' "$last"
     fi) > "$SHIFU_HOME/launch.txt"
    case "$SHIFU_TEST_RESTORE" in
      # The agent's hook knows its name from the pane's own environment (-e SHIFU_ID=...), not from the server's.
      asleep-tell)
        nonce=$(sed -n 's/^SHIFU_WAKE_ID=\([^ ]*\) .*/\1/p' "$SHIFU_HOME/launch.txt")
        printf '{"session_id":"saved-conversation","source":"resume"}' | SHIFU_WAKE_ID="$nonce" TMUX_PANE=%new SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex SessionStart ;;
      prompt-*) printf '{"session_id":"saved-conversation"}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex UserPromptSubmit ;;
      late-*)
        if [ ! -e "$SHIFU_HOME/failed-once" ]; then
          : > "$SHIFU_HOME/failed-once"
          case "$SHIFU_TEST_RESTORE" in
            late-prompt-*|late-resume-*) printf '{}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex UserPromptSubmit ;;
            late-end-*) printf '{}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex SessionEnd ;;
            late-newid-*) printf '{"session_id":"newer-conversation"}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex UserPromptSubmit ;;
          esac
          exit 1
        fi ;;
      idfail-hook-*) printf '{"session_id":"newer-conversation"}' | SHIFU_ID=codex-restore "$SHIFU_TEST_CLI" hook codex UserPromptSubmit; exit 1 ;;
      fail-*|race-fail-*|idfail-*|server-gone-launch-fails|asleep-tell-fail) exit 1 ;;
    esac
    case " $* " in *" new-session "*) printf '%%new @new\n';; esac
    ;;
esac
"#);
    // The children's tmux is the script above, so no server starts. The guard's folder is their `TMUX_TMPDIR`, where
    // Shifu keeps its start lock, under the name they use; each child is issued a home of its own for it.
    let server = common::test_dir::TmuxServer::new(shifu::tmux::find_tmux_bin(), "isolated-test");
    for scenario in ["new", "dead", "prompt-new", "prompt-dead", "fresh", "claude", "fail-new", "fail-dead", "active", "server-gone", "server-gone-launch-fails",
        "race-new", "race-fail-new", "race-workbench-dead", "native-resume-new", "fresh-forgets-new",
        "retry-resume-new", "retry-old-new", "idfail-fresh-new", "idfail-retry-new", "idfail-workbench-dead", "idfail-hook-new",
        "pi-resume-new", "pi-resume-workbench-dead", "retry-legacy-work-new",
        "late-prompt-new", "late-prompt-workbench-dead", "late-end-new", "late-end-workbench-dead",
        "late-newid-new", "late-newid-workbench-dead", "late-resume-new", "late-resume-workbench-dead",
        "legacy-turn-new", "legacy-turn-workbench-dead", "asleep-tell", "asleep-tell-fail"] {
        let home = common::test_dir::issue(&format!("shifu-restore-status-{pid}-{scenario}"), &server).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap());
        // The guard's folder, `TMUX_TMPDIR`, with the variables of an enclosing tmux gone.
        let out = server.env(&mut child)
            .args(["--exact", "restored_sessions_and_activity_without_startup_callbacks", "--nocapture"])
            .env("SHIFU_TEST_RESTORE", scenario).env("SHIFU_TEST_CLI", env!("CARGO_BIN_EXE_shifu"))
            .env("SHIFU_HOME", home.path()).env("SHIFU_SOCKET", server.name())
            .env("SHIFU_TMUX", &tmux).env("SHIFU_ID", NAME)
            .output().unwrap();
        assert!(out.status.success(), "{scenario}: {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    fs::remove_dir_all(root).unwrap();
}

/// The child run by hand, not by its parent (#484): its environment could name the running Shifu's home, as a Shifu
/// terminal's does. It refuses before it writes anything there: here a home of the test's own, named by its real path,
/// with a file in it, both left as they were.
#[test]
fn the_child_run_by_hand_writes_nothing() {
    let dir = common::test_dir::TestDir::new("restore-by-hand");
    let user = dir.join("user");
    fs::create_dir(&user).unwrap();
    fs::create_dir(dir.join("home")).unwrap();
    let home = dir.join("home").canonicalize().unwrap();
    fs::write(home.join("sentinel"), "not the test's").unwrap();
    let before = common::child::entries(&home);
    let mut run = Command::new(std::env::current_exe().unwrap());
    let out = common::clean_env(&mut run, &user)
        .args(["--exact", "restored_sessions_and_activity_without_startup_callbacks", "--nocapture"])
        .env("SHIFU_TEST_RESTORE", "new").env("SHIFU_TEST_CLI", env!("CARGO_BIN_EXE_shifu"))
        .env("SHIFU_HOME", &home).env("SHIFU_SOCKET", "isolated-test").env("TMUX_TMPDIR", dir.path())
        .env("SHIFU_TMUX", "/does/not/exist").env("SHIFU_ID", NAME)
        .output().unwrap();
    let report = common::child::report(&out);
    assert_eq!(fs::read_to_string(home.join("sentinel")).unwrap(), "not the test's", "{report}");
    assert_eq!(common::child::entries(&home), before, "it wrote in the home: {report}");
    assert!(!out.status.success() && report.contains("refusing"), "{report}");
}
