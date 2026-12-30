//! Exercise the real preflight in a private home. The only permitted tmux operation is listing panes.
use super::*;
use crate::test_dir::{self, TmuxServer};
use serde_json::json;
use shifu::{agent, app_session};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn same_task_in_plain_and_compressed_history() {
    const CHILD: &str = "SHIFU_PAST_HISTORY_TEST";
    if std::env::var_os(CHILD).is_none() {
        let name = format!("shifu-past-history-{}", std::process::id());
        let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), name.clone());
        let home = test_dir::issue(&name, &server).unwrap();
        let tmux = home.join("tmux");
        fs::write(&tmux, r#"#!/bin/sh
echo "$5" >> "$SHIFU_HOME/commands"
[ "$5" = list-panes ] || exit 1
if [ -f "$SHIFU_HOME/compete" ]; then
    mv "$SHIFU_HOME/compete" "$CODEX_HOME/sessions/other-lead.jsonl"
fi
"#).unwrap();
        fs::set_permissions(&tmux, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        let out = server.env(&mut command)
            .args(["--exact", "pasttasks::history_tests::same_task_in_plain_and_compressed_history", "--nocapture"])
            .env(CHILD, "1").env("HOME", home.path()).env("CODEX_HOME", home.join("codex"))
            .env("SHIFU_HOME", home.path()).env("SHIFU_SOCKET", server.name()).env("SHIFU_TMUX", tmux)
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        print!("{stdout}");
        assert!(out.status.success() && stdout.contains("1 passed"), "{}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    // SAFETY: getppid has no preconditions.
    let (socket, home) = test_dir::issued(unsafe { libc::getppid() }).unwrap();
    assert_eq!(agent::shifu_home(), home);
    let sessions = home.join("codex/sessions");
    assert_eq!(crate::limits::codex_sessions_dir(), sessions);
    let cfg = Config { home: home.clone(), socket, shifu_bin: "/fixture/no-launch".into(), user_statusline: None };
    let day = sessions.join("2026/12/28");
    fs::create_dir_all(&day).unwrap();
    fs::create_dir(home.join("agents")).unwrap();
    let names = ["lead", "author", "tester", "editor", "analyst"];
    let selected = "0199a2b4-1111-7000-8000-000000000005";
    let task = json!({"id":"case","project":"/fixture","name":"Example","created_at":1,"agents":names});
    fs::write(home.join("tasks.json"), json!({"tasks":[task]}).to_string()).unwrap();
    let path = |id: &str| day.join(format!("rollout-2026-12-28T00-00-00-{id}.jsonl"));
    let header = |id: &str| format!("{}\n", json!({"type":"session_meta","payload":{"id":id,"cwd":"/fixture"}}));
    // Five members and two child transcripts. The selected member is last so a previous clear member cannot mask it.
    for name in names {
        let session = if name == "analyst" { selected } else { name };
        let record = json!({"name":name,"kind":"codex","command":"codex","cwd":"/fixture","created_at":1,
            "status":"exited","status_since":1,"window_id":null,"pane_id":null,"session_id":session,
            "last_message":null,"turn_done":false,"asleep":true});
        fs::write(home.join(format!("agents/{name}.json")), record.to_string()).unwrap();
    }
    for id in ["lead", "author", "tester", "editor", "child1", "child2"] {
        fs::write(path(id), header(id)).unwrap();
    }
    let call = json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async",
        "call_id":"q","arguments":json!({"questions":[{"title":"Which day?"}]}).to_string()}});
    let receipt = json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"q","output":"{\"accepted\":true}"}});
    let reply = json!([{"questionItemId":json!(["request_user_input_async", "q", 0]).to_string(),"answer":"Friday"}]);
    let answer = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{
        "type":"input_text","text":format!("<send_user_message_question_reply>{reply}</send_user_message_question_reply>")}] }});
    // Put the decisive events after several decoder and reader buffers of unrelated output.
    let padding = json!({"type":"response_item","payload":{"type":"function_call_output",
        "call_id":"padding","output":"fixed".repeat(8192)}});
    let prefix = header(selected) + &format!("{padding}\n").repeat(128);
    let plain = path(selected);
    let packed = plain.with_extension("jsonl.zst");
    let mut comparisons = Vec::new();
    for (case, events, pending) in [
        ("clear", String::new(), false),
        ("pending", format!("{call}\n{receipt}\n"), true),
        ("answered", format!("{call}\n{receipt}\n{answer}\n"), false),
    ] {
        let text = prefix.clone() + &events;
        let compressed = zstd::stream::encode_all(text.as_bytes(), 1).unwrap();
        let expected = if pending { vec!["analyst: an answer is pending".to_string()] } else { vec![] };
        for (file, contents) in [(&plain, text.as_bytes()), (&packed, &compressed[..])] {
            fs::write(file, contents).unwrap();
            let before = app_session::FileStamp::read(file).unwrap();
            let start = std::time::Instant::now();
            let first = check(&cfg, "case", None).unwrap();
            for _ in 1..5 {
                let again = check(&cfg, "case", None).unwrap();
                assert_eq!(again.fingerprint, first.fingerprint);
                assert_eq!(again.reasons, first.reasons);
            }
            println!("{case} {:?}: 5 checks in {:?}, {} bytes, {:?}", file.extension().unwrap(), start.elapsed(), contents.len(), first.reasons);
            assert_eq!(fs::read(file).unwrap(), contents);
            assert_eq!(app_session::FileStamp::read(file).unwrap(), before);
            assert_eq!(fs::read_dir(&day).unwrap().count(), 7);
            assert_eq!(plain.exists(), file == &plain);
            assert_eq!(packed.exists(), file == &packed);
            if file == &packed {
                // Neither closing nor reply delivery may acquire the new read-only fallback.
                assert!(crate::search::SearchCache::open_questions_now(selected).is_err());
                assert!(crate::search::SearchCache::reply_log(selected).is_none());
            }
            fs::rename(file, home.join(format!("{case}-{}", file.file_name().unwrap().to_str().unwrap()))).unwrap();
            comparisons.push((first.reasons, expected.clone()));
        }
    }
    // Simulate a concurrent writer when the first pane check runs, after lead's history was read.
    fs::write(&packed, pack(&header(selected))).unwrap();
    assert!(check(&cfg, "case", None).unwrap().reasons.is_empty());
    fs::write(home.join("compete"), header("lead")).unwrap();
    assert_eq!(check(&cfg, "case", None).err().as_deref(), Some("Task changed during the check"));
    assert!(sessions.join("other-lead.jsonl").is_file());
    assert!(!plain.exists());
    let commands = fs::read_to_string(home.join("commands")).unwrap();
    assert!(!commands.is_empty() && commands.lines().all(|s| s == "list-panes"));
    for (actual, expected) in comparisons { assert_eq!(actual, expected); }
}

const META: &str = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"original\"}}\n";

/// A sessions folder of its own.
fn sessions(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::create(test_dir::root().join(format!("past-tasks-{tag}"))).unwrap()
}

fn pack(data: &str) -> Vec<u8> {
    zstd::stream::encode_all(data.as_bytes(), 1).unwrap()
}

#[test]
fn incomplete_or_misidentified_history_is_never_clear() {
    let dir = sessions("unreadable-history");
    let path = dir.join("rollout-original.jsonl.zst");
    let read = || Histories::under(dir.path().into()).questions("original");
    assert!(read().is_err());
    let complete = pack(META);
    let mut truncated = complete.clone();
    truncated.pop();
    let mut tail = complete.clone();
    tail.extend_from_slice(b"junk");
    for bytes in [
        vec![], pack(""), pack("\n"), truncated, tail,
        pack(&META.replace("original", "wrong")), pack(&format!("{META}{META}")),
        pack(&format!("{META}{{broken}}\n")), pack(META.trim_end()),
        pack(&format!("{META}{}\n", json!({"type":"response_item","payload":{
            "type":"function_call", "name":"request_user_input", "call_id":"a", "arguments":"broken"}}))),
    ] {
        fs::write(&path, bytes).unwrap();
        assert!(read().is_err());
    }
    // A second frame may contain the only question, even without a receipt.
    let event = json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async",
        "call_id":"a","arguments":json!({"questions":[{"title":"Continue?"}]}).to_string()}});
    let mut frames = complete;
    frames.extend(pack(&format!("{event}\n")));
    fs::write(&path, &frames).unwrap();
    assert_eq!(read().unwrap(), 1);
    let unknown = json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"{\"error\":null}"}});
    frames.extend(pack(&format!("{unknown}\n")));
    fs::write(&path, &frames).unwrap();
    assert!(read().is_err());
    let mut unidentified = event.clone();
    unidentified["payload"].as_object_mut().unwrap().remove("call_id");
    let mut untitled = event.clone();
    untitled["payload"]["arguments"] = json!({"questions":[{}]}).to_string().into();
    let plain = path.with_extension("");
    for bad in [unidentified, untitled] {
        let data = format!("{META}{bad}\n");
        fs::write(&path, pack(&data)).unwrap();
        assert!(read().is_err(), "an unidentified question cannot count as answered");
        fs::rename(&path, dir.join("held")).unwrap();
        fs::write(&plain, data).unwrap();
        assert!(read().is_err(), "the same plain event must block too");
        fs::rename(&plain, dir.join("held-plain")).unwrap();
    }
}

#[test]
fn another_tools_failure_cannot_clear_a_question_with_the_same_id() {
    let dir = sessions("conflicting-question-id");
    let question = json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async",
        "call_id":"q","arguments":json!({"questions":[{"title":"Continue?"}]}).to_string()}});
    let other = json!({"type":"response_item","payload":{"type":"function_call","name":"lookup","call_id":"q","arguments":"{}"}});
    let failed = json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"q","output":{"error":"lookup failed"}}});
    let mut cleared = Vec::new();
    for (case, text) in [
        ("question first", format!("{META}{question}\n{other}\n{failed}\n")),
        ("lookup first", format!("{META}{other}\n{question}\n{failed}\n")),
        ("duplicate lookup failure", format!("{META}{other}\n{failed}\n{question}\n{failed}\n")),
    ] {
        for (ext, bytes) in [("jsonl", text.as_bytes().to_vec()), ("jsonl.zst", pack(&text))] {
            let path = dir.join(format!("rollout-original.{ext}"));
            fs::write(&path, bytes).unwrap();
            let result = Histories::under(dir.path().into()).questions("original");
            if matches!(result, Ok(0)) { cleared.push((case, ext)); }
            fs::rename(path, dir.join("held")).unwrap();
        }
    }
    assert!(cleared.is_empty(), "unanswered question cleared (case, format): {cleared:?}");

    // An unrelated call and its own failure must not obscure a verifiably open question.
    let mut distinct = question;
    distinct["payload"]["call_id"] = json!("different");
    let text = format!("{META}{other}\n{distinct}\n{failed}\n");
    fs::write(dir.join("rollout-original.jsonl.zst"), pack(&text)).unwrap();
    assert_eq!(Histories::under(dir.path().into()).questions("original").unwrap(), 1);
}

#[test]
fn an_ambiguous_or_changing_source_keeps_the_task_visible() {
    let dir = sessions("ambiguous-history");
    let root = dir.path();
    let plain = root.join("rollout-original.jsonl");
    let packed = plain.with_extension("jsonl.zst");
    let read = || Histories::under(root.into()).questions("original");
    fs::write(&packed, pack(META)).unwrap();
    let before = Histories::under(root.into());
    assert_eq!(before.questions("original").unwrap(), 0);
    assert!(before.unchanged());
    fs::write(&plain, META).unwrap();
    assert!(read().is_err(), "two representations");
    assert!(!before.unchanged(), "a competing path appeared during preflight");
    fs::rename(&plain, root.join("held")).unwrap();
    fs::create_dir(&plain).unwrap();
    assert!(read().is_err(), "a conflicting directory at the nominal path");
    fs::rename(&plain, root.join("held-dir")).unwrap();
    let other = root.join("other-original.jsonl.zst");
    fs::write(&other, pack(META)).unwrap();
    assert!(read().is_err(), "two compressed histories");
    fs::rename(&other, &packed).unwrap();
    assert!(!before.unchanged(), "same data in a different file");
    fs::hard_link(&packed, root.join("alias")).unwrap();
    assert!(read().is_err(), "hard link");
    fs::rename(&packed, root.join("saved")).unwrap();
    std::os::unix::fs::symlink(root.join("saved"), &packed).unwrap();
    assert!(read().is_err(), "symlink");
}
