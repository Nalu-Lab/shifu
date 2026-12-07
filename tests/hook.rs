//! `shifu hook` 作为子进程跑：喂 stdin，检查 agent 文件和 stdout。

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shifu-test-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("agents")).unwrap();
    dir
}

fn write_agent(home: &Path, name: &str, status: &str) {
    let json = format!(
        r#"{{"name":"{name}","kind":"claude","command":"claude","cwd":"/tmp","created_at":100,
        "status":"{status}","status_since":100,"window_id":"@1","pane_id":"%1","session_id":null,"last_message":null}}"#
    );
    fs::write(home.join("agents").join(format!("{name}.json")), json).unwrap();
}

fn read_agent(home: &Path, name: &str) -> serde_json::Value {
    let text = fs::read_to_string(home.join("agents").join(format!("{name}.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// 返回 (退出码, stdout, stderr)。不带 TMUX 环境，所以不会碰任何 tmux。
fn run_hook(home: &Path, shifu_id: Option<&str>, event: &str, stdin: &str) -> (i32, Vec<u8>, Vec<u8>) {
    run_hook_env(home, shifu_id, event, stdin, &[])
}

fn run_hook_env(home: &Path, shifu_id: Option<&str>, event: &str, stdin: &str, envs: &[(&str, &Path)]) -> (i32, Vec<u8>, Vec<u8>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
    cmd.args(["hook", "claude", event])
        .env("SHIFU_HOME", home)
        .env_remove("SHIFU_ID")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(id) = shifu_id {
        cmd.env("SHIFU_ID", id);
    }
    let mut child = cmd.spawn().unwrap();
    // A hook that refuses at once (an unsafe SHIFU_ID) may exit before reading stdin; its exit code is what counts.
    if let Err(e) = child.stdin.take().unwrap().write_all(stdin.as_bytes()) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), out.stdout, out.stderr)
}

#[test]
fn permission_request_sets_needs_approval_silently() {
    let home = temp_home("perm");
    write_agent(&home, "claude-p", "running");
    let (code, stdout, stderr) = run_hook(&home, Some("claude-p"), "PermissionRequest", r#"{"tool_name":"Bash","session_id":"s-1"}"#);
    assert_eq!(code, 0);
    assert!(stdout.is_empty(), "stdout 必须为空");
    assert!(stderr.is_empty(), "stderr 必须为空");
    let a = read_agent(&home, "claude-p");
    assert_eq!(a["status"], "needs_approval");
    assert_eq!(a["session_id"], "s-1");
    assert!(a["status_since"].as_u64().unwrap() > 100);
}

#[test]
fn stop_records_last_message() {
    let home = temp_home("stop");
    write_agent(&home, "claude-p", "running");
    let (code, stdout, _) = run_hook(&home, Some("claude-p"), "Stop", r#"{"last_assistant_message":"README 改好了"}"#);
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
    let a = read_agent(&home, "claude-p");
    assert_eq!(a["status"], "needs_reply");
    assert_eq!(a["last_message"], "README 改好了");
}

#[test]
fn full_event_sequence_through_processes() {
    let home = temp_home("seq");
    write_agent(&home, "claude-p", "starting");
    let steps = [
        ("SessionStart", "{}", "idle"),
        ("UserPromptSubmit", "{}", "running"),
        ("PreToolUse", r#"{"tool_name":"Bash"}"#, "running"),
        ("PermissionRequest", r#"{"tool_name":"Bash"}"#, "needs_approval"),
        ("PostToolUse", r#"{"tool_name":"Bash"}"#, "running"),
        ("Stop", "{}", "needs_reply"),
        // A sub-agent still finishing up does not wake it; its own tool starting does.
        ("PreToolUse", r#"{"tool_name":"Bash","agent_id":"a1"}"#, "needs_reply"),
        ("PreToolUse", r#"{"tool_name":"Bash"}"#, "running"),
        ("Stop", "{}", "needs_reply"),
        ("SessionEnd", "{}", "exited"),
        ("UserPromptSubmit", "{}", "running"),
        ("SessionEnd", "{}", "exited"),
        ("PostToolUse", r#"{"tool_name":"exec_command"}"#, "running"),
        ("Stop", "{}", "needs_reply"),
    ];
    for (event, stdin, want) in steps {
        let (code, stdout, _) = run_hook(&home, Some("claude-p"), event, stdin);
        assert_eq!(code, 0);
        assert!(stdout.is_empty());
        assert_eq!(read_agent(&home, "claude-p")["status"], want, "{event} 之后");
    }
}

#[test]
fn without_shifu_id_nothing_changes() {
    let home = temp_home("noid");
    write_agent(&home, "claude-p", "running");
    let before = fs::read(home.join("agents/claude-p.json")).unwrap();
    let (code, stdout, stderr) = run_hook(&home, None, "Stop", "{}");
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());
    assert_eq!(fs::read(home.join("agents/claude-p.json")).unwrap(), before);
}

#[test]
fn missing_agent_file_or_garbage_stdin_still_exits_zero() {
    let home = temp_home("missing");
    let (code, stdout, stderr) = run_hook(&home, Some("nobody"), "Stop", "not json at all");
    assert_eq!((code, stdout.is_empty(), stderr.is_empty()), (0, true, true));
    assert!(!home.join("agents/nobody.json").exists());

    write_agent(&home, "claude-p", "running");
    let (code, stdout, _) = run_hook(&home, Some("claude-p"), "Stop", "not json at all");
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
    assert_eq!(read_agent(&home, "claude-p")["status"], "needs_reply");
}

#[test]
fn corrupt_agent_file_logs_and_exits_zero() {
    let home = temp_home("corrupt");
    fs::write(home.join("agents/claude-p.json"), "{ broken").unwrap();
    let (code, stdout, stderr) = run_hook(&home, Some("claude-p"), "Stop", "{}");
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());
    let log = fs::read_to_string(home.join("hook-errors.log")).unwrap();
    assert!(log.contains("Stop"), "{log}");
}

#[test]
fn unsafe_shifu_id_is_refused() {
    let home = temp_home("unsafe");
    let (code, stdout, _) = run_hook(&home, Some("../evil"), "Stop", "{}");
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
    assert!(!home.join("evil.json").exists());
}

/// 假 tmux：把收到的参数一行一行记到 `calls`，`exit_code` 不是 0 时往 stderr 写字并失败。
fn fake_tmux(home: &Path, exit_code: i32) -> (PathBuf, PathBuf) {
    let calls = home.join("tmux-calls.txt");
    let script = home.join("fake-tmux");
    common::write_script(
        &script,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n[ {exit_code} -ne 0 ] && echo 'no server' >&2\nexit {exit_code}\n", calls.display()),
    );
    (script, calls)
}

fn with_tmux<'a>(script: &'a Path, tmux_var: &'a Path, pane: &'a Path) -> [(&'static str, &'a Path); 3] {
    [("SHIFU_TMUX", script), ("TMUX", tmux_var), ("TMUX_PANE", pane)]
}

#[test]
fn status_change_sets_the_pane_option_through_the_servers_socket() {
    let home = temp_home("pane-opt");
    write_agent(&home, "claude-p", "running");
    let (script, calls) = fake_tmux(&home, 0);
    let envs = with_tmux(&script, Path::new("/tmp/fake-sock,123,0"), Path::new("%7"));
    let (code, stdout, stderr) = run_hook_env(&home, Some("claude-p"), "Stop", "{}", &envs);
    assert_eq!((code, stdout.is_empty(), stderr.is_empty()), (0, true, true));
    assert_eq!(fs::read_to_string(&calls).unwrap(), "-S /tmp/fake-sock set-option -p -t %7 @shifu_status needs_reply\n");

    // 状态没变（Stop 之后再来一个 Stop）就不再调 tmux
    let (code, _, _) = run_hook_env(&home, Some("claude-p"), "Stop", "{}", &envs);
    assert_eq!(code, 0);
    assert_eq!(fs::read_to_string(&calls).unwrap().lines().count(), 1);
}

#[test]
fn no_tmux_call_without_tmux_or_pane_variables() {
    let home = temp_home("no-tmux-env");
    write_agent(&home, "claude-p", "running");
    let (script, calls) = fake_tmux(&home, 0);
    let (code, _, _) = run_hook_env(&home, Some("claude-p"), "Stop", "{}", &[("SHIFU_TMUX", script.as_path())]);
    assert_eq!(code, 0);
    let only_tmux = [("SHIFU_TMUX", script.as_path()), ("TMUX", Path::new("/tmp/s,1,0"))];
    write_agent(&home, "claude-p", "running");
    let (code, _, _) = run_hook_env(&home, Some("claude-p"), "Stop", "{}", &only_tmux);
    assert_eq!(code, 0);
    assert!(!calls.exists(), "没有 TMUX 和 TMUX_PANE 两个变量时不该调 tmux");
    assert_eq!(read_agent(&home, "claude-p")["status"], "needs_reply");
}

#[test]
fn failing_tmux_is_logged_and_hook_still_succeeds_silently() {
    let home = temp_home("tmux-fails");
    write_agent(&home, "claude-p", "running");
    let (script, _) = fake_tmux(&home, 1);
    let envs = with_tmux(&script, Path::new("/tmp/fake-sock,123,0"), Path::new("%7"));
    let (code, stdout, stderr) = run_hook_env(&home, Some("claude-p"), "Stop", "{}", &envs);
    assert_eq!((code, stdout.is_empty(), stderr.is_empty()), (0, true, true));
    assert_eq!(read_agent(&home, "claude-p")["status"], "needs_reply", "状态文件照样写");
    let log = fs::read_to_string(home.join("hook-errors.log")).unwrap();
    assert!(log.contains("no server"), "{log}");
}

/// The app renames a conversation (or records its pane) while one of its hooks fires: each reads the record,
/// changes its own field and writes the whole file back. The hook has to wait for the writer already at work and
/// then apply its event on top of what that writer saved, or one of the two changes is lost.
#[test]
fn a_hook_waits_for_another_writer_of_the_record_and_keeps_its_change() {
    let home = temp_home("lock");
    write_agent(&home, "claude-p", "running");
    let record = home.join("agents").join("claude-p.json");

    // macOS checks a freshly built binary on its first run, which can take longer than the wait below.
    run_hook(&home, None, "Stop", "");

    // The other writer: takes the lock, has read the record, and has not written yet.
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(home.join("agents").join(".lock")).unwrap();
    lock.lock().unwrap();
    let mut renamed = read_agent(&home, "claude-p");
    renamed["label"] = "改简历".into();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shifu"));
    cmd.args(["hook", "claude", "Stop"]).env("SHIFU_HOME", &home).env("SHIFU_ID", "claude-p").env_remove("TMUX").env_remove("TMUX_PANE");
    let mut hook = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    hook.stdin.take().unwrap().write_all(r#"{"last_assistant_message":"README 改好了"}"#.as_bytes()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(read_agent(&home, "claude-p")["status"], "running", "the hook wrote while another writer held the record");

    fs::write(&record, serde_json::to_string(&renamed).unwrap()).unwrap();
    lock.unlock().unwrap();
    assert!(hook.wait().unwrap().success());
    let a = read_agent(&home, "claude-p");
    assert_eq!((a["label"].as_str(), a["status"].as_str(), a["last_message"].as_str()), (Some("改简历"), Some("needs_reply"), Some("README 改好了")));
}

/// Reports back (#366): a turn a `shifu tell` from another conversation started sends its closing line back to that
/// conversation when it finishes; a turn the person starts afterwards reports nothing.
#[test]
fn a_told_turn_reports_back_to_its_sender_when_it_finishes() {
    let home = temp_home("report");
    write_agent(&home, "claude-lead", "idle");
    let mut lead = read_agent(&home, "claude-lead");
    lead["session_id"] = "s-lead".into();
    fs::write(home.join("agents/claude-lead.json"), lead.to_string()).unwrap();
    write_agent(&home, "claude-w", "idle");
    fs::create_dir_all(home.join("inbox/claude-w")).unwrap();
    let told = serde_json::json!({"id": "tell-1-2", "agent": "claude-w", "session_id": "s-w", "pane": "%1", "cwd": "/tmp",
        "agent_created_at": 100, "created_at": 100, "text": "(from claude-lead) review PR 12", "phase": "written", "from": "claude-lead", "sent_as": "tell", "from_created_at": lead["created_at"], "turns_ended": 0});
    fs::write(home.join("inbox/claude-w/tell-1-2.json"), told.to_string()).unwrap();
    // How many turns of session s-w have ended, as delivery reads it.
    let turns = || fs::read_to_string(home.join("inbox/claude-w/.stopped")).ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["s-w"]["turns"].as_u64()).unwrap_or(0);
    let reports = || fs::read_dir(home.join("inbox/claude-lead")).map(|d| d.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("report-")).count()).unwrap_or(0);

    let (code, _, err) = run_hook(&home, Some("claude-w"), "UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) review PR 12"}"#);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let (code, _, err) = run_hook(&home, Some("claude-w"), "Stop", r#"{"session_id":"s-w","last_assistant_message":"Reviewed PR 12: two issues, both fixed."}"#);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    assert_eq!(reports(), 1);
    let report = fs::read_dir(home.join("inbox/claude-lead")).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("report-")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&fs::read_to_string(report.path()).unwrap()).unwrap();
    assert_eq!(report["from"], "claude-w");
    assert!(report["text"].as_str().unwrap().contains("Reviewed PR 12: two issues, both fixed."), "{report}");

    // The person's own next turn: nothing goes back.
    run_hook(&home, Some("claude-w"), "UserPromptSubmit", r#"{"session_id":"s-w","prompt":"now tidy the README"}"#);
    run_hook(&home, Some("claude-w"), "Stop", r#"{"session_id":"s-w","last_assistant_message":"Tidied."}"#);
    assert_eq!(reports(), 1);

    // Handed over again, then the person's turn comes while a broken receipt makes the queue's own step fail: the
    // earlier handover is still forgotten, so the person's result does not go to the lead.
    let mut again = told.clone();
    again["id"] = "tell-1-3".into();
    again["text"] = "(from claude-lead) and PR 13".into();
    fs::write(home.join("inbox/claude-w/tell-1-3.json"), again.to_string()).unwrap();
    run_hook(&home, Some("claude-w"), "UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) and PR 13"}"#);
    fs::write(home.join("inbox/claude-w/tell-1-4.json"), "{broken").unwrap();
    run_hook(&home, Some("claude-w"), "UserPromptSubmit", r#"{"session_id":"s-w","prompt":"my own question"}"#);
    run_hook(&home, Some("claude-w"), "Stop", r#"{"session_id":"s-w","last_assistant_message":"My own answer."}"#);
    assert_eq!(reports(), 1);
    fs::remove_file(home.join("inbox/claude-w/tell-1-4.json")).unwrap();

    // The transcript scan confirmed a tell before its prompt hook ran: the hook still takes it, once, when the
    // submission came after the last turn ended. HOME points at a transcript of the test's own.
    let transcript = home.join(".claude/projects/p/s-w.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, "x".repeat(50)).unwrap();
    let hook = |event: &str, stdin: &str| run_hook_env(&home, Some("claude-w"), event, stdin, &[("HOME", home.as_path())]);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"Idle."}"#);
    fs::write(&transcript, "x".repeat(90)).unwrap();
    let mut seen = told.clone();
    seen["id"] = "tell-1-5".into();
    seen["text"] = "(from claude-lead) and PR 14".into();
    seen["phase"] = "received".into();
    seen["transcript"] = transcript.to_string_lossy().into_owned().into();
    seen["native_receipt_end"] = 90.into();
    fs::write(home.join("inbox/claude-w/tell-1-5.json"), seen.to_string()).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) and PR 14"}"#);
    fs::write(&transcript, "x".repeat(200)).unwrap();
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"PR 14 merged."}"#);
    assert_eq!(reports(), 2);
    // The person types the same text later: that turn is theirs.
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) and PR 14"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"Again."}"#);
    assert_eq!(reports(), 2);

    // A tell no hook took (its prompt hook failed), confirmed by the scan at a submission before the turn that has
    // since ended: when the person later types the same text, that turn is theirs too.
    let mut missed = told.clone();
    missed["id"] = "fixed-id".into();
    missed["text"] = "continue".into();
    missed["phase"] = "received".into();
    missed["transcript"] = transcript.to_string_lossy().into_owned().into();
    missed["native_receipt_end"] = 150.into();
    fs::write(home.join("inbox/claude-w/fixed-id.json"), missed.to_string()).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);

    // The same, when the transcript could not be read as the delegated turn ended: no boundary is known, so the
    // person's later turn is not taken for it.
    let receipt = |id: &str, text: &str, end: u64| {
        let mut row = told.clone();
        row["id"] = id.into();
        row["text"] = text.into();
        row["phase"] = "received".into();
        row["transcript"] = transcript.to_string_lossy().into_owned().into();
        row["native_receipt_end"] = end.into();
        fs::write(home.join(format!("inbox/claude-w/{id}.json")), row.to_string()).unwrap();
    };
    fs::write(&transcript, "x".repeat(260)).unwrap();
    receipt("fixed-2", "continue 2", 250);
    let hidden = transcript.with_extension("hidden");
    fs::rename(&transcript, &hidden).unwrap();
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"Delegated work done."}"#);
    fs::rename(&hidden, &transcript).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 2"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);

    // And when another session ended a turn in between and this one was resumed: each session keeps its own.
    fs::write(&transcript, "x".repeat(300)).unwrap();
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"Known again."}"#);
    receipt("fixed-3", "continue 3", 280);
    fs::write(transcript.with_file_name("s-b.jsonl"), "y".repeat(10)).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-b","prompt":"other session"}"#);
    hook("Stop", r#"{"session_id":"s-b","last_assistant_message":"Other session done."}"#);
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 3"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);

    // A tell still marked Written (its prompt hook failed) whose submission the transcript shows before the turn that
    // has since ended: the person's later "continue 5" is theirs.
    let user_line = |text: &str| format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": text}}));
    let base = format!("{}\n", "x".repeat(300));
    fs::write(&transcript, format!("{base}{}", user_line("continue 5"))).unwrap();
    let written = |id: &str, text: &str, offset: usize| {
        let mut row = told.clone();
        row["turns_ended"] = turns().into();
        row["id"] = id.into();
        row["text"] = text.into();
        row["phase"] = "written".into();
        row["transcript"] = transcript.to_string_lossy().into_owned().into();
        row["transcript_offset"] = offset.into();
        fs::write(home.join(format!("inbox/claude-w/{id}.json")), row.to_string()).unwrap();
    };
    written("fixed-5", "continue 5", base.len());
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"Delegated turn done."}"#);
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 5"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);

    // The same with no transcript cursor kept for it (delivery could not read the transcript): nothing shows it came
    // after the boundary, so it is confirmed but reports nothing. (A delegated row beyond the scan window is the
    // case above too: the cursor it was written at, not a scan, decides.)
    let mut blind = told.clone();
    blind["id"] = "fixed-5b".into();
    blind["text"] = "continue 5b".into();
    blind["phase"] = "written".into();
    fs::write(home.join("inbox/claude-w/fixed-5b.json"), blind.to_string()).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 5b"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);

    // Delivered, then Interrupt with the transcript the same length (its user row written late): the tell was the
    // interrupted turn's, so the person's later "continue 5c" is theirs. A tell delivered after the Interrupt at the
    // same length is the next turn's.
    let len = fs::metadata(&transcript).unwrap().len() as usize;
    written("fixed-5c", "continue 5c", len);
    hook("Interrupt", r#"{"session_id":"s-w"}"#);
    let before = fs::read_to_string(&transcript).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 5c"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 2);
    assert_eq!(fs::read_to_string(&transcript).unwrap(), before);
    hook("Interrupt", r#"{"session_id":"s-w"}"#);
    written("tell-5d", "(from claude-lead) PR 14b", len);
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) PR 14b"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"PR 14b done."}"#);
    assert_eq!(reports(), 3);

    // Codex's Esc (Interrupt) ends a turn as Stop does: a tell the scan confirmed before it is not the person's next.
    let len = fs::metadata(&transcript).unwrap().len();
    receipt("fixed-6", "continue 6", len);
    fs::write(&transcript, format!("{base}{}{}", user_line("continue 5"), user_line("continue 6"))).unwrap();
    hook("Interrupt", r#"{"session_id":"s-w"}"#);
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"continue 6"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"The person's own result."}"#);
    assert_eq!(reports(), 3);

    // A tell delivered now, after those boundaries, still reports: not in the transcript yet, or already past it.
    let len = fs::metadata(&transcript).unwrap().len() as usize;
    written("tell-7", "(from claude-lead) PR 15", len);
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) PR 15"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"PR 15 done."}"#);
    assert_eq!(reports(), 4);
    let len = fs::metadata(&transcript).unwrap().len() as usize;
    written("tell-8", "(from claude-lead) PR 16", len);
    let before = fs::read_to_string(&transcript).unwrap();
    fs::write(&transcript, format!("{before}{}", user_line("(from claude-lead) PR 16"))).unwrap();
    hook("UserPromptSubmit", r#"{"session_id":"s-w","prompt":"(from claude-lead) PR 16"}"#);
    hook("Stop", r#"{"session_id":"s-w","last_assistant_message":"PR 16 done."}"#);
    assert_eq!(reports(), 5);
    fs::remove_dir_all(&home).unwrap();
}
