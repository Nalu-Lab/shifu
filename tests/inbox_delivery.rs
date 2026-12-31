//! The real CLI, disk queue, tmux adapter and hook acknowledgement, with only the terminal boundary isolated.
mod common;

use shifu::{
    agent::{Agent, Kind},
    inbox::{self, Phase},
    status::Status,
    tmux::Tmux,
};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

/// One test at a time: each points the process environment at its own fixture.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Fixture {
    root: std::path::PathBuf,
    home: std::path::PathBuf,
    native_log: std::path::PathBuf,
    agent: Agent,
    _turn: std::sync::MutexGuard<'static, ()>,
}

/// A fake tmux with one Codex conversation in pane `%1`, and the environment pointing at them.
fn fixture(name: &str) -> Fixture {
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = common::test_dir::root().join(format!("shifu-inbox-{name}-{}", std::process::id()));
    fs::create_dir_all(root.join("home/agents")).unwrap();
    fs::create_dir_all(root.join("codex/sessions")).unwrap();
    let native_log = root.join("codex/sessions/rollout-native-demo.jsonl");
    fs::write(
        &native_log,
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"native-demo\"}}\n",
    )
    .unwrap();
    let home = root.join("home");
    let fake = root.join("tmux");
    common::write_script(
        &fake,
        r##"#!/usr/bin/env python3
import os, pathlib, sys
p=pathlib.Path(os.environ['INBOX_FIXTURE']); a=sys.argv[5:]
pane=a[a.index('-t')+1] if '-t' in a else None
screen=p/('welcome' if pane=='%3' else 'screen')
if a[0]=='list-panes':
 def row(pane, window, title):
  fields=f'{pane} 0 {window} 0'
  if 'pane_title' not in a[-1]: return fields
  return fields+'\t'+title if 'pane_dead' in a[-1] else pane+' '+title
 print(row('%1','@1','Task'))
 if (p/'both-ready').exists(): print(row('%2','@2','Second'))
 if (p/'welcome').exists(): print(row('%3','@3','Fresh Codex'))
elif a[0]=='display-message' and a[-1]=='#{pane_pid}': print((p/'welcome-pid').read_text())
elif a[0]=='display-message' and a[-1]=='#{pane_in_mode}': print('1' if (p/'copy-mode').exists() else '0')
elif a[0]=='capture-pane':
 if (p/'stop-on-capture').exists(): (p/'STOP').touch()
 print('› keep my draft' if pane=='%2' and not (p/'both-ready').exists() else screen.read_text())
elif a[0]=='set-buffer': (p/'buffer').write_text(a[a.index('--')+1])
elif a[0]=='paste-buffer':
 with (p/'pastes').open('a') as f: f.write((p/'buffer').read_text()+'\n')
 text=(p/'buffer').read_text()
 if (p/'edit-after-paste').exists(): text=text.replace('blue file','bluefile')
 screen.write_text('Working\n'+('»' if pane=='%3' else '›')+' '+text+'\nGPT-6')
 if (p/'stop-on-paste').exists(): (p/'STOP').touch()
 if (p/'scroll-after-paste').exists(): (p/'copy-mode').touch()
elif a[0]=='send-keys':
 with (p/'enters').open('a') as f: f.write('Enter\n')
 if (p/'fail').exists(): sys.exit(1)
 screen.write_text('Working\n'+('»' if pane=='%3' else '›')+' Ask Codex to do anything\nGPT-6')
"##,
    );
    let agent = Agent {
        name: "codex-demo".into(),
        kind: Kind::Codex,
        command: "codex".into(),
        cwd: root.to_string_lossy().into(),
        created_at: 1,
        status: Status::Running,
        status_since: 1,
        window_id: Some("@1".into()),
        pane_id: Some("%1".into()),
        session_id: Some("native-demo".into()),
        last_message: None, waiting_for: None, approval: None,
        model: None,
        effort: None,
        label: None, turn_done: false, silent: false, prompted: None, asleep: false, pending_work: false, rev: 0, wait: Default::default(), earlier: Default::default(),
    };
    fs::write(
        home.join("agents/codex-demo.json"),
        serde_json::to_vec(&agent).unwrap(),
    )
    .unwrap();
    // The tests of this binary take turns (`fixture`'s guard); other integration binaries have separate environments.
    unsafe {
        std::env::set_var("SHIFU_HOME", &home);
        std::env::set_var("SHIFU_SOCKET", "inbox-fixture");
        std::env::set_var("SHIFU_TMUX", &fake);
        std::env::set_var("INBOX_FIXTURE", &root);
        std::env::set_var("CODEX_HOME", root.join("codex"));
    }
    Fixture { root, home, native_log, agent, _turn }
}

#[test]
fn a_wake_without_a_confirmed_session_does_not_release_the_queue() {
    let Fixture { root, home, agent, _turn, .. } = fixture("pending-wake");
    let tmux = Tmux::from_env();
    let wake = home.join("agents/.wake-codex-demo");
    fs::write(root.join("screen"), "Working\n› Ask Codex to do anything\nGPT-6").unwrap();
    // Even an unreadable attempt must fail closed. A stopped or expired input stays cancelled.
    fs::write(&wake, "interrupted").unwrap();
    inbox::enqueue(&home, &agent, "expired", "old", Some(1), None).unwrap();
    inbox::enqueue(&home, &agent, "pending", "save this", None, None).unwrap();
    let receipt = |id| inbox::receipt(&home, &agent.name, id).unwrap();
    let pump = || inbox::pump_one(&home, std::slice::from_ref(&agent), &tmux).unwrap();
    pump();
    assert_eq!(receipt("expired").phase, Phase::Cancelled);
    assert_eq!(receipt("pending").phase, Phase::Queued);
    assert_eq!(receipt("pending").queue_wait, Some(inbox::QueueWait::Starting));
    assert!(!root.join("pastes").exists() && !root.join("enters").exists());
    let send = |id| Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["tell", "codex-demo", "--queue", "--id", id, "save this"]).output().unwrap();
    for (id, expected) in [("pending", "已排队"), ("missing", "未入队"), ("expired", "已取消")] {
        let result = send(id);
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success() && message.contains(expected), "{message}");
    }
    assert!(!inbox::has_receipt(&home, &agent.name, "missing"));
    fs::remove_file(wake).unwrap();
    fs::write(root.join("screen"), "Working\n› local draft\nGPT-6").unwrap();
    pump();
    assert!(!root.join("pastes").exists(), "a draft still prevents delivery");
    fs::write(root.join("screen"), "Working\n› Ask Codex to do anything\nGPT-6").unwrap();
    pump();
    assert_eq!(receipt("pending").phase, Phase::Written);
    pump();
    assert_eq!(fs::read_to_string(root.join("pastes")).unwrap(), "save this\n");
    assert_eq!(fs::read_to_string(root.join("enters")).unwrap(), "Enter\n");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn queued_native_input_preserves_drafts_and_never_retries_an_ambiguous_send() {
    let Fixture { root, home, native_log, agent, _turn } = fixture("delivery");
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shifu"))
            .args(args)
            .output()
            .unwrap()
    };
    let enqueue = |id: &str, text: &str| {
        let out = cli(&["tell", "codex-demo", "--queue", "--id", id, text]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    enqueue("z-first", "first instruction");
    enqueue("a-second", "second instruction");
    fs::write(root.join("screen"), "Working\n› keep my draft\nGPT-6").unwrap();
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert!(!root.join("pastes").exists());
    assert_eq!(
        inbox::receipt(&home, &agent.name, "z-first").unwrap().phase,
        Phase::Queued
    );
    // A draft in the input box: the pump the desktop keeps remembers the whole queue as held, and why.
    let mut pump = inbox::InboxPump::default();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    let held = &pump.held()["codex-demo"];
    assert_eq!((held.count, held.reason), (2, inbox::QueueWait::Composer));
    assert!(!root.join("pastes").exists());
    // Scrolled back with an empty box: a paste would arrive but its Enter would go to copy mode, so it waits.
    fs::write(root.join("screen"), "Working\n› \nGPT-6").unwrap();
    fs::write(root.join("copy-mode"), "").unwrap();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    assert_eq!(pump.held()["codex-demo"].reason, inbox::QueueWait::Scrolled);
    assert_eq!(inbox::receipt(&home, &agent.name, "z-first").unwrap().phase, Phase::Queued);
    assert!(!root.join("pastes").exists());
    fs::remove_file(root.join("copy-mode")).unwrap();
    fs::write(root.join("screen"), "Working\n› keep my draft\nGPT-6").unwrap();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    assert_eq!(pump.held()["codex-demo"].reason, inbox::QueueWait::Composer);
    // Status reads only receipts for this conversation and never exposes their message bodies.
    let path = home.join("inbox/codex-demo/z-first.json");
    let mut oldest: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    oldest["created_at"] = 1.into();
    fs::write(&path, oldest.to_string()).unwrap();
    let mut previous = oldest.clone();
    previous["session_id"] = "previous-session".into();
    fs::write(path.with_file_name("previous.json"), previous.to_string()).unwrap();
    let report = cli(&["status", "--json"]);
    assert!(report.status.success());
    let rows: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(rows[0]["queued"]["count"], 2);
    assert_eq!(rows[0]["queued"]["oldest"], 1);
    assert_eq!(rows[0]["queued"]["reason"], "composer");
    fs::write(home.join("system-language"), "en").unwrap();
    let status = cli(&["status"]);
    let text = String::from_utf8(status.stdout).unwrap();
    assert!(text.contains("input box"), "{text}");
    assert!(!text.contains("first instruction"));
    assert_eq!(fs::read_to_string(&path).unwrap(), oldest.to_string());
    // Legacy receipts without a FIFO timestamp are delivered in ID order. A younger
    // head must not hide the older message behind it, even before the worker's next visit.
    let second_path = path.with_file_name("a-second.json");
    let second = fs::read(&second_path).unwrap();
    let mut legacy_second: serde_json::Value = serde_json::from_slice(&second).unwrap();
    legacy_second.as_object_mut().unwrap().remove("queued_at_ns");
    fs::write(&second_path, legacy_second.to_string()).unwrap();
    let mut legacy_first = oldest.clone();
    legacy_first.as_object_mut().unwrap().remove("queued_at_ns");
    fs::write(&path, legacy_first.to_string()).unwrap();
    let legacy = cli(&["status", "--json"]);
    let rows: serde_json::Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(rows[0]["queued"]["oldest"], 1);
    assert_eq!(rows[0]["queued"]["reason"], "unchecked");
    fs::write(&path, oldest.to_string()).unwrap();
    fs::write(&second_path, second).unwrap();
    fs::remove_file(path.with_file_name("previous.json")).unwrap();
    fs::write(
        root.join("screen"),
        "Working\n› Ask Codex to do anything\n\nGPT-6\n? for shortcuts",
    )
    .unwrap();
    // The desktop input gate can defer the send even after the draft has been cleared.
    inbox::InboxPump::default().tick(&home, &[agent.clone()], &Tmux::from_env(), |_, _| Ok(())).unwrap();
    let report = cli(&["status", "--json"]);
    let rows: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(rows[0]["queued"]["reason"], "input_busy");
    assert!(!root.join("pastes").exists());
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("pastes")).unwrap(),
        "first instruction\n"
    );
    assert_eq!(
        inbox::receipt(&home, &agent.name, "z-first").unwrap().phase,
        Phase::Written
    );
    // Native acknowledgement is a separate event; it cannot be inferred from a successful write.
    let mut child = Command::new(env!("CARGO_BIN_EXE_shifu"))
        .args(["hook", "codex", "UserPromptSubmit"])
        .env("SHIFU_ID", &agent.name)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"session_id":"native-demo","prompt":"first instruction"}"#)
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(
        inbox::receipt(&home, &agent.name, "z-first").unwrap().phase,
        Phase::Received
    );
    enqueue("z-first", "first instruction"); // same id: no new message
    assert!(
        !cli(&[
            "tell",
            "codex-demo",
            "--queue",
            "--id",
            "z-first",
            "different instruction"
        ])
        .status
        .success()
    );
    inbox::cancel(&home, &agent.name, "a-second").unwrap();
    enqueue("ambiguous", "one attempt");
    fs::write(root.join("fail"), "1").unwrap();
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, &agent.name, "ambiguous")
            .unwrap()
            .phase,
        Phase::Unknown
    );
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("pastes"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    fs::remove_file(root.join("fail")).unwrap();
    enqueue("identity", "do not retarget");
    let mut changed = agent.clone();
    changed.session_id = Some("other-native".into());
    inbox::pump_one(&home, &[changed], &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, &agent.name, "identity")
            .unwrap()
            .phase,
        Phase::Cancelled
    );
    assert!(
        cli(&[
            "tell",
            "codex-demo",
            "--queue",
            "--id",
            "expired",
            "--expires-at",
            "1",
            "too late"
        ])
        .status
        .success()
    );
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, &agent.name, "expired").unwrap().phase,
        Phase::Cancelled
    );
    let mut approval = agent.clone();
    approval.status = Status::NeedsApproval;
    assert!(inbox::enqueue(&home, &approval, "approval", "yes", None, None).is_err());
    assert!(inbox::enqueue(&home, &agent, "control", "\x1b[201~ injected", None, None).is_err());
    let stop = root.join("STOP");
    fs::write(&stop, "").unwrap();
    inbox::enqueue(&home, &agent, "stopped", "do not send", None, Some(&stop)).unwrap();
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, &agent.name, "stopped").unwrap().phase,
        Phase::Cancelled
    );
    fs::remove_file(&stop).unwrap();
    // A held message that runs out while its pane is being looked at is not reported as held for another round.
    fs::write(root.join("screen"), "Working\n› keep my draft\nGPT-6").unwrap();
    inbox::enqueue(&home, &agent, "ran-out", "never sent", None, Some(&stop)).unwrap();
    let pastes = fs::read_to_string(root.join("pastes")).unwrap();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    assert_eq!(pump.held()["codex-demo"].reason, inbox::QueueWait::Composer);
    fs::write(root.join("screen"), "Working\n› Ask Codex to do anything\nGPT-6").unwrap();
    fs::write(root.join("stop-on-capture"), "").unwrap();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    assert!(pump.held().is_empty());
    let ran_out = inbox::receipt(&home, &agent.name, "ran-out").unwrap();
    assert_eq!((ran_out.phase, ran_out.queue_wait), (Phase::Queued, Some(inbox::QueueWait::Composer)));
    assert_eq!(fs::read_to_string(root.join("pastes")).unwrap(), pastes);
    fs::remove_file(root.join("stop-on-capture")).unwrap();
    pump.tick(&home, std::slice::from_ref(&agent), &Tmux::from_env(), |_, send| send()).unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "ran-out").unwrap().phase, Phase::Cancelled);
    fs::remove_file(&stop).unwrap();
    fs::write(
        root.join("screen"),
        "Working\n› Ask Codex to do anything\nGPT-6",
    )
    .unwrap();
    fs::write(root.join("stop-on-paste"), "").unwrap();
    let enters = fs::read_to_string(root.join("enters")).unwrap();
    inbox::enqueue(
        &home,
        &agent,
        "stopped-after-paste",
        "leave this draft unsent",
        None,
        Some(&stop),
    )
    .unwrap();
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, &agent.name, "stopped-after-paste")
            .unwrap()
            .phase,
        Phase::Unknown
    );
    assert_eq!(fs::read_to_string(root.join("enters")).unwrap(), enters);
    fs::remove_file(root.join("stop-on-paste")).unwrap();
    fs::write(
        root.join("screen"),
        "Working\n› Ask Codex to do anything\nGPT-6",
    )
    .unwrap();
    enqueue("native-log", "accepted by native log");
    inbox::pump_one(&home, &[agent.clone()], &Tmux::from_env()).unwrap();
    fs::OpenOptions::new().append(true).open(&native_log).unwrap().write_all(
        b"{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"accepted by native log\"}]}}\n").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(
        inbox::receipt(&home, "codex-demo", "native-log")
            .unwrap()
            .phase,
        Phase::Received
    );
    enqueue("repeat-1", "check again");
    enqueue("repeat-2", "check again");
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    let event = serde_json::json!({"type": "response_item", "payload": {
        "type": "message", "role": "user", "content": [{"type": "input_text", "text": "check again"}]
    }});
    let log_input = || writeln!(fs::OpenOptions::new().append(true).open(&native_log).unwrap(), "{event}").unwrap();
    log_input();
    // One native user event confirms the first send. The identical second message is only written so far.
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "repeat-1").unwrap().phase, Phase::Received);
    assert_eq!(inbox::receipt(&home, &agent.name, "repeat-2").unwrap().phase, Phase::Written);
    log_input();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "repeat-2").unwrap().phase, Phase::Received);
    // Both identical submissions reach Written before any native evidence exists.
    enqueue("overlap-1", "overlapping same text");
    enqueue("overlap-2", "overlapping same text");
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    inbox::acknowledge(&home, &agent, "overlapping same text").unwrap();
    let overlap = serde_json::json!({"type":"response_item","payload":{
        "type":"message","role":"user","content":[{"type":"input_text","text":"overlapping same text"}]
    }});
    writeln!(fs::OpenOptions::new().append(true).open(&native_log).unwrap(), "{overlap}").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    for id in ["overlap-1", "overlap-2"] {
        assert_eq!(inbox::receipt(&home, &agent.name, id).unwrap().phase, Phase::Written);
    }
    // A hook and its single transcript row are one receipt, not two.
    inbox::acknowledge(&home, &agent, "overlapping same text").unwrap();
    for id in ["overlap-1", "overlap-2"] {
        assert_eq!(inbox::receipt(&home, &agent.name, id).unwrap().phase, Phase::Written);
    }
    writeln!(fs::OpenOptions::new().append(true).open(&native_log).unwrap(), "{overlap}").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    for id in ["overlap-1", "overlap-2"] {
        assert_eq!(inbox::receipt(&home, &agent.name, id).unwrap().phase, Phase::Received);
    }
    // Old, fully accounted-for identical sends do not permanently disable hooks.
    enqueue("overlap-3", "overlapping same text");
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    inbox::acknowledge(&home, &agent, "overlapping same text").unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "overlap-3").unwrap().phase, Phase::Received);
    // Its delayed transcript cannot confirm the next send, even after the hook.
    enqueue("overlap-4", "overlapping same text");
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    writeln!(fs::OpenOptions::new().append(true).open(&native_log).unwrap(), "{overlap}").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    inbox::acknowledge(&home, &agent, "overlapping same text").unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "overlap-4").unwrap().phase, Phase::Written);
    writeln!(fs::OpenOptions::new().append(true).open(&native_log).unwrap(), "{overlap}").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, &agent.name, "overlap-4").unwrap().phase, Phase::Received);
    // A draft holds this conversation's first message but must not starve a different conversation.
    let busy = Agent { name: "codex-busy".into(), pane_id: Some("%2".into()), ..agent.clone() };
    shifu::agent::save(&busy).unwrap();
    inbox::enqueue(&home, &busy, "on-hold", "after your draft", None, None).unwrap();
    enqueue("free", "ready for the other conversation");
    inbox::pump_one(&home, &[busy.clone(), agent.clone()], &Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, "codex-busy", "on-hold").unwrap().phase, Phase::Queued);
    assert_eq!(inbox::receipt(&home, "codex-demo", "free").unwrap().phase, Phase::Written);
    // A busy queue gets one turn, then another ready conversation gets its oldest message.
    fs::write(root.join("both-ready"), "").unwrap();
    enqueue("first-turn", "first conversation has more work");
    enqueue("next-turn", "first conversation still has more work");
    let agents = [agent, busy];
    let mut pump = inbox::InboxPump::default();
    let mut tick = || pump.tick(&home, &agents, &Tmux::from_env(), |_, send| send()).unwrap();
    tick();
    assert_eq!(inbox::receipt(&home, "codex-demo", "first-turn").unwrap().phase, Phase::Written);
    tick();
    assert_eq!(inbox::receipt(&home, "codex-busy", "on-hold").unwrap().phase, Phase::Written);
    assert_eq!(inbox::receipt(&home, "codex-demo", "next-turn").unwrap().phase, Phase::Queued);
    tick();
    assert_eq!(inbox::receipt(&home, "codex-demo", "next-turn").unwrap().phase, Phase::Written);
    let submitted = fs::read(root.join("enters")).unwrap();
    fs::write(root.join("edit-after-paste"), "").unwrap();
    inbox::enqueue(&home, &agents[0], "spacing", "Review the blue file.", None, None).unwrap();
    tick();
    assert_eq!(inbox::receipt(&home, "codex-demo", "spacing").unwrap().phase, Phase::Unknown);
    assert_eq!(fs::read(root.join("enters")).unwrap(), submitted);

    let fresh = Agent {
        name: "codex-fresh".into(),
        pane_id: Some("%3".into()),
        window_id: Some("@3".into()),
        created_at: 2,
        session_id: None,
        status: Status::Starting,
        ..agents[0].clone()
    };
    shifu::agent::save(&fresh).unwrap();
    let welcome = ">_ OpenAI Codex (v0.200.0)\nTo get started, describe a task\n\n» Ask Codex to do anything\n\n← for agents · ? for shortcuts\n";
    fs::write(root.join("welcome"), welcome).unwrap();
    fs::write(root.join("welcome-pid"), "333").unwrap();
    let out = cli(&["tell", &fresh.name, "--queue", "--id", "first", "Start with this note."]);
    assert!(out.status.success(), "{out:?}");
    assert!(inbox::receipt(&home, &fresh.name, "first").unwrap().session_id.is_none());
    let out = cli(&["ask", &fresh.name, "--wait", "0", "What should we look at next?"]);
    assert!(out.status.success(), "{out:?}");
    let asked = inbox::recent(&home, &fresh.name).unwrap().into_iter().find(|row| row.id != "first").unwrap().id;
    let before = fs::read(root.join("enters")).unwrap();
    fs::write(root.join("welcome"), welcome.replace("Ask Codex to do anything", "unfinished draft")).unwrap();
    let pump_fresh = || inbox::pump_one(&home, std::slice::from_ref(&fresh), &Tmux::from_env()).unwrap();
    pump_fresh();
    assert_eq!(fs::read(root.join("enters")).unwrap(), before);
    assert_eq!(inbox::receipt(&home, &fresh.name, "first").unwrap().phase, Phase::Queued);
    fs::write(root.join("welcome"), welcome).unwrap();
    pump_fresh();
    assert_eq!(inbox::receipt(&home, &fresh.name, "first").unwrap().phase, Phase::Written);
    // Even if the welcome screen still shows, wait for the native session before submitting the next row.
    fs::write(root.join("welcome"), welcome).unwrap();
    pump_fresh();
    assert_eq!(inbox::receipt(&home, &fresh.name, &asked).unwrap().phase, Phase::Queued);
    assert_eq!(fs::read(root.join("enters")).unwrap(), [before, b"Enter\n".to_vec()].concat());
    fs::remove_file(root.join("edit-after-paste")).unwrap();
    let hook = |event, payload: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_shifu"))
            .args(["hook", "codex", event])
            .env("SHIFU_ID", &fresh.name)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(payload).unwrap();
        assert!(child.wait().unwrap().success());
    };
    hook("SessionStart", br#"{"session_id":"native-fresh"}"#);
    hook("UserPromptSubmit", br#"{"session_id":"native-fresh","prompt":"Start with this note."}"#);
    let first = inbox::receipt(&home, &fresh.name, "first").unwrap();
    assert_eq!((first.phase, first.session_id.as_deref()), (Phase::Received, Some("native-fresh")));
    pump_fresh(); // The watcher can still have a snapshot from before the submit hook.
    assert_eq!(inbox::receipt(&home, &fresh.name, &asked).unwrap().phase, Phase::Queued);
    let native = shifu::agent::load(&fresh.name).unwrap().unwrap();
    inbox::pump_one(&home, &[native], &Tmux::from_env()).unwrap();
    let followup = inbox::receipt(&home, &fresh.name, &asked).unwrap();
    assert_eq!(followup.phase, Phase::Written);
    assert_eq!(followup.session_id.as_deref(), Some("native-fresh"));
    assert!(inbox::original_text(&followup).unwrap().contains("What should we look at next?"));

    // Retrying a dead launch can keep the same pane ID but starts a different process.
    let replacement = Agent { created_at: 3, ..fresh };
    shifu::agent::save(&replacement).unwrap();
    fs::write(root.join("welcome"), welcome).unwrap();
    let out = cli(&["tell", &replacement.name, "--queue", "--id", "stale", "For that launch only."]);
    assert!(out.status.success(), "{out:?}");
    fs::write(root.join("welcome-pid"), "334").unwrap();
    let before = fs::read(root.join("enters")).unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&replacement), &Tmux::from_env()).unwrap();
    assert_eq!(inbox::receipt(&home, &replacement.name, "stale").unwrap().phase, Phase::Cancelled);
    assert_eq!(fs::read(root.join("enters")).unwrap(), before);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_pane_scrolled_back_between_the_paste_and_the_enter_is_not_submitted_or_retried() {
    let Fixture { root, home, agent, _turn, .. } = fixture("scrolled-after-paste");
    fs::write(root.join("screen"), "Working\n› Ask Codex to do anything\nGPT-6").unwrap();
    inbox::enqueue(&home, &agent, "scrolled", "read this when you are back", None, None).unwrap();
    // Not in copy mode when the pane is looked at; another tmux client enters it right after the paste.
    fs::write(root.join("scroll-after-paste"), "").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(fs::read_to_string(root.join("pastes")).unwrap(), "read this when you are back\n");
    assert!(root.join("copy-mode").exists());
    assert!(!root.join("enters").exists(), "Enter would have gone to copy mode");
    let receipt = inbox::receipt(&home, &agent.name, "scrolled").unwrap();
    assert_eq!(receipt.phase, Phase::Unknown);
    assert_eq!(
        receipt.reason.as_deref(),
        Some("composer changed after paste; input not submitted, inspect original pane")
    );
    // Back at the latest output with an empty box: the unsent message is still not sent a second time.
    fs::remove_file(root.join("scroll-after-paste")).unwrap();
    fs::remove_file(root.join("copy-mode")).unwrap();
    fs::write(root.join("screen"), "Working\n› Ask Codex to do anything\nGPT-6").unwrap();
    inbox::pump_one(&home, std::slice::from_ref(&agent), &Tmux::from_env()).unwrap();
    assert_eq!(fs::read_to_string(root.join("pastes")).unwrap(), "read this when you are back\n");
    assert!(!root.join("enters").exists());
    assert_eq!(inbox::receipt(&home, &agent.name, "scrolled").unwrap().phase, Phase::Unknown);
    fs::remove_dir_all(root).unwrap();
}
