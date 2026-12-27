use super::*;
use crate::computer::foreground::{Gate, Mode};
use crate::computer::observation::execute_gated;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_common::test_dir::root().join(format!("shifu-record-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn b64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// 2026-12-07T09:30:00.123Z
fn fixed_time() -> SystemTime { UNIX_EPOCH + Duration::from_millis(1_796_635_800_123) }

fn relay(dir: &Path) -> Relay {
    let mut relay = Relay::new(dir.to_path_buf());
    relay.clock = Box::new(fixed_time);
    relay
}

impl Relay {
    /// What the current CLI sends: the stop generation read when the request started (here, now), unless the test
    /// sets one. `handle` itself is what an older client without it reaches.
    fn handle_current(&mut self, mut request: Value, forward: impl FnOnce(&Value) -> Result<Value, String>) -> Result<Value, String> {
        if request.is_object() && request["stopGeneration"].is_null()
            && let Ok(control) = read_control(&self.dir) { request["stopGeneration"] = json!(control.generation); }
        self.handle(request, forward)
    }
}

fn lines(dir: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir.join("actions")) else { return out };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
    files.sort();
    for file in files {
        for line in fs::read_to_string(file).unwrap().lines() { out.push(serde_json::from_str(line).unwrap()); }
    }
    out
}

fn everything_written(dir: &Path) -> String {
    let mut all = String::new();
    for folder in [dir.join("actions"), dir.join("actions/shots")] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            all += &entry.file_name().to_string_lossy();
            if entry.path().is_file() { all += &String::from_utf8_lossy(&fs::read(entry.path()).unwrap()); }
        }
    }
    all
}

fn read_window(session: &str, window: u64, shot: &[u8]) -> (Value, Value) {
    (json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":session,"windowId":window}}),
     json!({"id":1,"ok":true,"result":{"snapshot":{"app":{"name":"Fixture","bundleId":"dev.example.fixture","pid":42},"window":{"id":window},"treeText":"3 button Save"},
        "screenshot":{"format":"png","data":b64(shot)}}}))
}

fn action_response(window: u64, verification: Value, target: Value, shot: &[u8]) -> Value {
    json!({"id":1,"ok":true,"result":{
        "snapshot":{"app":{"name":"Fixture","bundleId":"dev.example.fixture","pid":42},"window":{"id":window},"treeText":"~ 3 button Save","treeDiff":true},
        "screenshot":{"format":"png","data":b64(shot)},
        "action":{"targetWindowId":window,"path":"accessibility","verification":verification,"target":target}}})
}

#[test]
fn a_click_is_recorded_in_the_agreed_format_with_the_screenshots_the_caller_already_had() {
    let dir = temp("golden");
    let mut relay = relay(&dir);
    let (mut read, seen) = read_window("s", 7, b"before pixels");
    read["conversation"] = json!("claude-a");
    read["task"] = json!("t-1");
    relay.handle_current(read, |_| Ok(seen.clone())).unwrap();
    let request = json!({"id":1,"method":"click","conversation":"claude-a","task":"t-1","stopGeneration":0,
        "params":{"app":"Fixture","session":"s","windowId":7,"elementIndex":3}});
    let response = action_response(7, json!({"state":"verified","property":"AXValue","expected":"e","actualPreview":"p"}),
        json!({"elementIndex":3,"role":"AXButton","name":"Save","point":{"x":110.5,"y":220.0,"display":0}}), b"after pixels");
    let forwarded = RefCell::new(Value::Null);
    let back = relay.handle_current(request, |r| { *forwarded.borrow_mut() = r.clone(); Ok(response.clone()) }).unwrap();
    assert_eq!(back, response, "the caller gets the helper's response unchanged");
    for key in ["conversation", "task", "stopGeneration"] { assert!(forwarded.borrow()[key].is_null(), "{key} reaches the helper"); }

    let records = lines(&dir);
    assert_eq!(records.len(), 1, "reads are not recorded");
    let mut record = records[0].clone();
    let id = record["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("1796635800123-"), "{id}");
    assert_eq!(fs::read(dir.join("actions/shots").join(format!("{id}-before.png"))).unwrap(), b"before pixels");
    assert_eq!(fs::read(dir.join("actions/shots").join(format!("{id}-after.png"))).unwrap(), b"after pixels");
    record["id"] = json!("ID");
    let golden: Value = serde_json::from_str(r#"{"v":1,"id":"ID","at":"2026-12-07T09:30:00.123Z","conversation":"claude-a",
        "task":"t-1","app":"Fixture","bundleId":"dev.example.fixture","windowId":7,"kind":"click","summary":"click \"Save\"",
        "ok":true,"verification":"verified","verificationReason":null,"point":{"x":110.5,"y":220.0,"display":0},"before":"ID-before.png",
        "after":"ID-after.png","error":null}"#.replace("ID-", &format!("{id}-")).as_str()).unwrap();
    assert_eq!(record, golden);
    assert!(fs::metadata(dir.join("actions/2026-12-07.jsonl")).unwrap().permissions().mode() & 0o777 == 0o600);
    assert!(fs::metadata(dir.join("actions/shots")).unwrap().permissions().mode() & 0o777 == 0o700);
    assert!(fs::metadata(dir.join("actions")).unwrap().permissions().mode() & 0o777 == 0o700);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_after_shot_becomes_the_next_actions_before_and_old_or_other_windows_give_none() {
    let dir = temp("before");
    let mut relay = relay(&dir);
    let click = |window: u64| json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","windowId":window,"x":5,"y":6}});
    let target = json!({"point":{"x":105.0,"y":206.0,"display":1}});
    relay.handle_current(click(7), |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"one"))).unwrap();
    relay.handle_current(click(7), |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"two"))).unwrap();
    relay.handle_current(click(8), |_| Ok(action_response(8, json!({"state":"unverified"}), target.clone(), b"three"))).unwrap();
    let records = lines(&dir);
    assert!(records[0]["before"].is_null(), "nothing was observed before the first click");
    assert_eq!(records[1]["before"], records[0]["after"], "the second click starts from the first one's result");
    assert!(records[2]["before"].is_null(), "another window's image is not this one's before");
    assert_eq!(records[0]["summary"], "click at (5, 6)");
    assert_eq!(records[0]["point"], json!({"x":105.0,"y":206.0,"display":1}));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_unverified_action_keeps_the_helpers_reason_code_and_never_the_values() {
    let dir = temp("reason");
    let mut relay = relay(&dir);
    let secret = "Zebra-Quartz-4417";
    let set = json!({"id":1,"method":"setValue","params":{"app":"Fixture","session":"s","windowId":7,"elementIndex":3,"value":secret}});
    let click = json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","windowId":7,"elementIndex":3}});
    let target = json!({"elementIndex":3,"role":"AXTextField"});
    let answers = [
        (set.clone(), json!({"state":"unverified","reason":"value_mismatch","expected":secret,"actualPreview":"Zebra"})),
        (click.clone(), json!({"state":"unverified","reason":"suspected_noop","expected":null,"actualPreview":null})),
        (click.clone(), json!({"state":"unverified","reason":"synthetic_input"})),
        // Not a code: whatever it says stays out, the state is still kept.
        (set.clone(), json!({"state":"unverified","reason":format!("typed {secret}"),"expected":secret})),
        (click.clone(), json!({"state":"unverified","reason":"x".repeat(33)})),
        (click.clone(), json!({"state":"verified","property":"AXValue"})),
    ];
    for (request, verification) in answers {
        relay.handle_current(request, |_| Ok(action_response(7, verification, target.clone(), b"after"))).unwrap();
    }
    let records = lines(&dir);
    let reasons: Vec<&Value> = records.iter().map(|r| &r["verificationReason"]).collect();
    assert_eq!(reasons, [&json!("value_mismatch"), &json!("suspected_noop"), &json!("synthetic_input"), &Value::Null, &Value::Null, &Value::Null]);
    assert!(records.iter().take(5).all(|r| r["verification"] == "unverified") && records[5]["verification"] == "verified");
    assert!(!everything_written(&dir).contains(secret), "no value reaches the record");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn typed_and_set_text_never_reaches_the_record_and_text_entry_keeps_no_images() {
    let secret = "Zebra-Quartz-4417 secret";
    let dir = temp("secret");
    let mut relay = relay(&dir);
    let (read, seen) = read_window("s", 7, b"window with the field");
    relay.handle_current(read, |_| Ok(seen.clone())).unwrap();
    let target = json!({"elementIndex":3,"role":"AXTextField","name":null,"point":{"x":1.0,"y":2.0,"display":0}});
    // set-value that worked: the helper's verification quotes the value it set and read back.
    let set = json!({"id":1,"method":"setValue","params":{"app":"Fixture","session":"s","windowId":7,"elementIndex":3,"value":secret}});
    let verified = json!({"state":"verified","property":"AXValue","expected":secret,"actualPreview":secret});
    relay.handle_current(set.clone(), |_| Ok(action_response(7, verified, target.clone(), b"shows the secret"))).unwrap();
    // set-value whose read-back differs, and a failure whose message quotes the text.
    let mismatch = json!({"state":"mismatch","property":"AXValue","expected":secret,"actualPreview":"Zebra-Q"});
    let mut failed = action_response(7, mismatch, target.clone(), b"shows part of it");
    failed["ok"] = json!(false);
    failed["error"] = json!({"code":"verification_failed","message":format!("expected {secret}")});
    relay.handle_current(set, |_| Ok(failed.clone())).unwrap();
    for method in ["typeText", "pasteText"] {
        let request = json!({"id":1,"method":method,"params":{"app":"Fixture","session":"s","windowId":7,"elementIndex":3,"text":secret}});
        relay.handle_current(request, |_| Ok(action_response(7, json!({"state":"verified","expected":secret}), target.clone(), b"typed"))).unwrap();
    }
    let records = lines(&dir);
    assert_eq!(records.len(), 4);
    let written = everything_written(&dir);
    assert!(!written.contains("Zebra"), "{written}");
    for record in &records {
        assert!(record["before"].is_null() && record["after"].is_null(), "{record}");
    }
    assert_eq!(records[0]["summary"], format!("set value of text field #3 ({} characters)", secret.chars().count()));
    assert_eq!(records[0]["verification"], "verified");
    assert_eq!(records[1]["verification"], "mismatch");
    assert_eq!(records[1]["error"], json!({"code":"verification_failed"}));
    assert_eq!(records[2]["summary"], format!("type {} characters into text field #3", secret.chars().count()));
    assert_eq!(records[3]["summary"], format!("paste {} characters", secret.chars().count()));
    assert!(fs::read_dir(dir.join("actions/shots")).map_or(true, |d| d.count() == 0), "no screenshot was stored");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_character_key_or_a_paste_shortcut_counts_as_text_entry() {
    let dir = temp("keys");
    let mut relay = relay(&dir);
    let key = |method: &str, key: &str| json!({"id":1,"method":method,"params":{"app":"Fixture","session":"s","windowId":7,"key":key}});
    let done = || Ok(action_response(7, json!({"state":"unverified"}), json!({}), b"pixels"));
    // Control-Y yanks killed text into a text view: text entry too, and the response carries a screenshot of it.
    for (method, spec) in [("pressKey", "q"), ("pressKey", "Shift+Q"), ("hotkey", "CmdOrCtrl+V"), ("pressKey", "cmd+v"), ("hotkey", "ctrl+y"),
                           ("pressKey", "Control+Y"), ("pressKey", "space"), ("pressKey", "secretword")] {
        relay.handle_current(key(method, spec), |_| done()).unwrap();
    }
    relay.handle_current(key("pressKey", "Return"), |_| done()).unwrap();
    relay.handle_current(key("hotkey", "CmdOrCtrl+S"), |_| done()).unwrap();
    let records = lines(&dir);
    let summaries: Vec<&str> = records.iter().map(|r| r["summary"].as_str().unwrap()).collect();
    assert_eq!(summaries, ["press a character key", "press a character key", "paste with a shortcut", "paste with a shortcut",
        "paste with a shortcut", "paste with a shortcut", "press a character key", "press a character key", "press Return", "hotkey CmdOrCtrl+S"]);
    for record in &records[..8] { assert!(record["after"].is_null() && record["before"].is_null(), "{record}"); }
    for record in &records[8..] { assert!(record["after"].is_string(), "{record}"); }
    assert!(!everything_written(&dir).contains("ctrl+y") && !everything_written(&dir).contains("Control+Y"), "the shortcut was named");
    assert!(!everything_written(&dir).contains("secretword"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_refuses_screen_changes_and_foreground_reads_but_not_background_reads_until_the_person_resumes() {
    let dir = temp("stop");
    let mut relay = relay(&dir);
    stop_all(&dir, fixed_time()).unwrap();
    let sent = RefCell::new(Vec::<String>::new());
    let send = |relay: &mut Relay, request: Value| relay.handle_current(request, |r| {
        sent.borrow_mut().push(r["method"].as_str().unwrap().to_string());
        Ok(json!({"id":1,"ok":true,"result":{}}))
    }).unwrap();
    for method in ["click", "setValue", "typeText", "pasteText", "pressKey", "hotkey", "scroll", "drag", "performSecondaryAction"] {
        let response = send(&mut relay, json!({"id":1,"method":method,"params":{"app":"Fixture","session":"s","elementIndex":1}}));
        assert_eq!(response["error"]["code"], "computer_stopped", "{method}");
        assert_eq!(response["result"]["recovery"]["nextStep"], "stop");
        assert_eq!(response["result"]["recovery"]["actionReported"], false);
    }
    for foreground in ["restoreWindow", "briefForeground", "keepForeground", "foregroundFallback"] {
        let response = send(&mut relay, json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s",foreground:true}}));
        assert_eq!(response["error"]["code"], "computer_stopped", "{foreground}");
    }
    assert!(sent.borrow().is_empty(), "{:?}", sent.borrow());
    for method in ["getAppState", "listWindows", "listApps", "handshake"] {
        assert_eq!(send(&mut relay, json!({"id":1,"method":method,"params":{"app":"Fixture","session":"s"}}))["ok"], true, "{method}");
    }
    let records = lines(&dir);
    assert_eq!(records.len(), 13, "every refusal is recorded, reads are not");
    for record in &records {
        assert_eq!(record["error"], json!({"code":"computer_stopped"}));
        assert!(record["before"].is_null() && record["after"].is_null());
    }
    assert_eq!(records[9]["kind"], "get-app-state");
    assert!(still_running(&dir, None).is_err(), "permissions is refused while stopped");

    // Resume is the person's: without macOS confirming the owner nothing changes.
    assert!(resume(&dir, fixed_time(), |_| Err("not confirmed".into())).is_err());
    assert!(read_control(&dir).unwrap().stopped);
    let asked = RefCell::new(String::new());
    resume(&dir, fixed_time(), |reason| { *asked.borrow_mut() = reason.to_string(); Ok(()) }).unwrap();
    assert!(!asked.borrow().is_empty());
    assert!(still_running(&dir, None).is_ok());
    let control = read_control(&dir).unwrap();
    assert_eq!(control, Control { stopped: false, stopped_at: Value::Null, generation: 1 });
    send(&mut relay, json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","elementIndex":1}}));
    assert_eq!(*sent.borrow().last().unwrap(), "click");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn control_json_has_the_agreed_shape_and_keeps_what_the_app_wrote() {
    let dir = temp("control");
    stop_all(&dir, fixed_time()).unwrap();
    let written: Value = serde_json::from_slice(&fs::read(dir.join(CONTROL_FILE)).unwrap()).unwrap();
    // The agent cursor is off unless the person turned it on.
    assert_eq!(written, json!({"v":1,"stopped":true,"stoppedAt":"2026-12-07T09:30:00.123Z","stopGeneration":1,"overlay":false}));
    assert_eq!(fs::metadata(dir.join(CONTROL_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    fs::write(dir.join(CONTROL_FILE), r#"{"v":1,"stopped":true,"stoppedAt":"earlier","stopGeneration":4,"overlay":false,"later":"x"}"#).unwrap();
    stop_all(&dir, fixed_time()).unwrap();
    let again: Value = serde_json::from_slice(&fs::read(dir.join(CONTROL_FILE)).unwrap()).unwrap();
    assert_eq!(again, json!({"v":1,"stopped":true,"stoppedAt":"earlier","stopGeneration":5,"overlay":false,"later":"x"}));
    resume(&dir, fixed_time(), |_| Ok(())).unwrap();
    let resumed: Value = serde_json::from_slice(&fs::read(dir.join(CONTROL_FILE)).unwrap()).unwrap();
    assert_eq!(resumed, json!({"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":5,"overlay":false,"later":"x"}));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_switch_counts_as_stopped() {
    let dir = temp("broken");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(CONTROL_FILE), "{not json").unwrap();
    let mut relay = relay(&dir);
    let response = relay.handle_current(json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","x":1,"y":1}}), |_| panic!("dispatched")).unwrap();
    assert_eq!(response["error"]["code"], "computer_stopped");
    assert!(still_running(&dir, None).is_err());
    let read = relay.handle_current(json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s"}}), |_| Ok(json!({"id":1,"ok":true}))).unwrap();
    assert_eq!(read["ok"], true, "background reads still work");
    let _ = fs::remove_dir_all(&dir);
}

/// A gate whose first reading says the person is busy; while it waits, `during_wait` runs once.
#[test]
fn a_wait_s_polls_are_not_what_the_caller_saw_so_they_never_become_a_before_image() {
    let dir = temp("polls");
    let relay = RefCell::new(relay(&dir));
    let busy = |shot: &[u8]| json!({"id":1,"ok":true,"result":{"snapshot":{"app":{"name":"Fixture","pid":42},"window":{"id":7},
        "treeText":"1 button Busy","truncation":{"truncated":false,"maxDepthReached":false}},"screenshot":{"format":"png","data":b64(shot)}}});
    let gate = waiting_gate(|| {});
    // A successful intermediate poll, then the final poll fails: the caller gets an error and no screenshot.
    let mut calls = 0;
    let wait = json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s","windowId":7,"waitFor":"Ready","timeoutMs":1000}});
    let outcome = execute_gated(wait, &gate, |r, _| {
        calls += 1;
        assert_eq!(r["interim"], true, "the CLI marks every step of a wait");
        relay.borrow_mut().handle_current(r, |f| {
            assert!(f["interim"].is_null(), "the mark reaches the helper");
            if calls == 1 { Ok(busy(b"poll pixels")) } else { Err("helper went away".into()) }
        })
    });
    assert!(outcome.is_err(), "{outcome:?}");
    assert_eq!(calls, 2);
    let click = json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","windowId":7,"x":5,"y":6}});
    let target = json!({"point":{"x":105.0,"y":206.0,"display":1}});
    relay.borrow_mut().handle_current(click.clone(), |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"after"))).unwrap();
    assert!(lines(&dir)[0]["before"].is_null(), "the poll's screenshot was used as the click's before image");
    assert!(!everything_written(&dir).contains("poll pixels"));

    // A click that waits: the caller is handed a later poll instead of the click's response, so its screenshot is
    // neither stored as the after image nor the next click's before image.
    let waiting_click = json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","windowId":7,"x":5,"y":6,"waitFor":"Ready","timeoutMs":0}});
    execute_gated(waiting_click, &gate, |r, _| relay.borrow_mut().handle_current(r, |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"unseen")))).unwrap();
    relay.borrow_mut().handle_current(click, |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"last"))).unwrap();
    let records = lines(&dir);
    assert_eq!(records.len(), 3);
    assert!(records[1]["after"].is_null(), "the waiting click's screenshot was stored");
    assert!(!everything_written(&dir).contains("unseen"));
    assert!(records[2]["before"].is_null(), "the waiting click's after image was not what the caller saw");

    // Without a wait the observation is the caller's, and it is the next click's before image.
    let (read, seen) = read_window("s", 7, b"seen pixels");
    relay.borrow_mut().handle_current(read, |_| Ok(seen.clone())).unwrap();
    let click = json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","windowId":7,"x":5,"y":6}});
    relay.borrow_mut().handle_current(click, |_| Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"next"))).unwrap();
    let before = lines(&dir)[3]["before"].as_str().unwrap().to_string();
    assert_eq!(fs::read(dir.join("actions/shots").join(before)).unwrap(), b"seen pixels");
    let _ = fs::remove_dir_all(&dir);
}

fn waiting_gate(during_wait: impl Fn() + 'static) -> Gate {
    let calls = Cell::new(0);
    Gate {
        mode: Mode::WhenIdle,
        idle_seconds: 10.0,
        person_idle: Box::new(move || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 { during_wait(); Some(0.0) } else { Some(100.0) }
        }),
        sleep: Box::new(|_| {}),
        clock: None,
        typing_wait: false,
        stop: Box::new(|| false),
        screen_locked: Box::new(|| None), in_desktop_session: || true, admitted: Default::default(),
    }
}

fn fake_helper(log: Rc<RefCell<Vec<Value>>>) -> impl FnMut(&Value) -> Result<Value, String> {
    move |request: &Value| {
        log.borrow_mut().push(request.clone());
        Ok(match request["method"].as_str().unwrap() {
            "handshake" => json!({"id":1,"ok":true,"result":{"supports":{"input":{"foregroundRestore":true}}}}),
            _ => json!({"id":1,"ok":true,"result":{"snapshot":{"window":{"id":7},"treeText":"1 button Busy","truncation":{"truncated":false,"maxDepthReached":false}}}}),
        })
    }
}

#[test]
fn a_click_waiting_for_the_person_is_cancelled_by_a_stop_even_if_resumed_during_the_wait() {
    let dir = temp("generation");
    let relay = RefCell::new(relay(&dir));
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut helper = fake_helper(log.clone());
    // The CLI notes the generation when the request starts, before the idle wait.
    let request = json!({"id":1,"method":"click","stopGeneration":generation(&dir).unwrap(),
        "params":{"app":"Fixture","session":"s","elementIndex":3,"restoreWindow":true}});
    let stop_dir = dir.clone();
    let gate = waiting_gate(move || {
        stop_all(&stop_dir, SystemTime::now()).unwrap();
        resume(&stop_dir, SystemTime::now(), |_| Ok(())).unwrap();
    });
    let response = execute_gated(request, &gate, |r, _| relay.borrow_mut().handle_current(r, &mut helper)).unwrap();
    assert_eq!(response["error"]["code"], "computer_stopped", "{response}");
    assert_eq!(response["result"]["recovery"]["nextStep"], "stop");
    let methods: Vec<String> = log.borrow().iter().map(|r| r["method"].as_str().unwrap().to_string()).collect();
    assert_eq!(methods, ["handshake"], "the helper never received the click");
    assert!(!read_control(&dir).unwrap().stopped, "the switch is back on, yet the old request stays cancelled");
    assert_eq!(lines(&dir).len(), 1, "the refusal is recorded");

    // Without the Stop the same click goes through.
    let fresh = json!({"id":1,"method":"click","stopGeneration":generation(&dir).unwrap(),
        "params":{"app":"Fixture","session":"s","elementIndex":3,"restoreWindow":true}});
    let calm = waiting_gate(|| {});
    execute_gated(fresh, &calm, |r, _| relay.borrow_mut().handle_current(r, &mut helper)).unwrap();
    assert!(log.borrow().iter().any(|r| r["method"] == "click"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_waiting_read_does_not_reach_its_foreground_fallback_after_a_stop() {
    let dir = temp("fallback");
    let relay = RefCell::new(relay(&dir));
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut helper = fake_helper(log.clone());
    let stop_dir = dir.clone();
    let mut polls = 0;
    // No stopGeneration: the rule holds for the foreground step itself, whoever the caller is.
    let request = json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s","windowId":7,
        "waitFor":"Ready","timeoutMs":400,"foregroundFallback":true}});
    let gate = waiting_gate(|| {});
    let response = execute_gated(request, &gate, |r, _| {
        polls += 1;
        if polls == 2 { stop_all(&stop_dir, SystemTime::now()).unwrap(); }
        relay.borrow_mut().handle_current(r, &mut helper)
    }).unwrap();
    assert!(polls > 2, "plain background polls continued after the Stop");
    assert!(log.borrow().iter().all(|r| r["params"]["briefForeground"].is_null()), "the foreground read was never sent");
    assert!(log.borrow().iter().filter(|r| r["method"] == "getAppState").count() >= 2);
    assert_eq!(response["error"]["code"], "computer_stopped", "{response}");
    let _ = fs::remove_dir_all(&dir);
}

/// `path`, holding `text`, last modified at `time`.
fn aged(path: PathBuf, text: &str, time: SystemTime) -> PathBuf {
    fs::write(&path, text).unwrap();
    File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    path
}

const DAY: Duration = Duration::from_secs(24 * 3600);

#[test]
fn what_shifu_recorded_is_deleted_after_fourteen_days_when_the_relay_starts_and_nothing_else() {
    let dir = temp("retention");
    let (actions, shots) = (dir.join("actions"), dir.join("actions/shots"));
    fs::create_dir_all(&shots).unwrap();
    let old = fixed_time() - 15 * DAY;
    let recent = fixed_time() - 13 * DAY;
    // The record writes its days itself: one begins with an action, one with an answer; the third is 13 days old.
    let day = |time: SystemTime| actions.join(format!("{}.jsonl", &iso_time(time)[..10]));
    let mut acting = relay(&dir);
    acting.clock = Box::new(move || old);
    let request = json!({"id":1,"method":"pressKey","params":{"app":"Fixture","session":"w","windowId":1,"key":"Return"}});
    acting.handle_current(request, |_| Ok(action_response(1, json!({"state":"unverified"}), json!({}), b"x"))).unwrap();
    for time in [old - DAY, recent] { answered(&dir, &json!({"id":"1798119972139-0000beef","apps":["com.apple.Notes"]}), true, |_| None, time).unwrap(); }
    for time in [old, old - DAY, recent] { File::options().write(true).open(day(time)).unwrap().set_modified(time).unwrap(); }
    for shot in fs::read_dir(&shots).unwrap() { fs::remove_file(shot.unwrap().path()).unwrap(); }
    // Its screenshots, and a write that a crash cut short.
    let id = record_id(old);
    let gone = [format!("{id}-before.jpg"), format!("{id}-after.png"), format!(".{id}-after.png.4711.0.tmp")].map(|name| aged(shots.join(name), "x", old));
    let new = aged(shots.join(format!("{}-after.png", record_id(recent))), "x", recent);
    // Someone else's, as old: pictures that are only named alike, and records of their own under a day's name.
    let later = format!("{id}-later.png");
    let copy = format!("copy of {id}-after.png");
    let theirs = ["2026-11-01-before.png", "2026-11-01-after.jpg", "mine.png", "after.png", ".mine.png.1.0.tmp", ".hidden", &later, &copy]
        .map(|name| aged(shots.join(name), "x", old));
    // A whole entry of the 5th, then the same with one thing not as Shifu writes it.
    let entry = json!({"v":1,"id":id,"at":"2026-11-05T08:00:00.000Z","kind":"click"});
    let but = |key: &str, value: Value| { let mut entry = entry.clone(); entry[key] = value; format!("{entry}\n") };
    let whole = format!("{entry}\n");
    let records = [("2026-11-01.jsonl", "{\"level\":\"info\"}\n".to_string()), ("2026-11-02.jsonl", String::new()), ("2026-11-03.jsonl", whole.clone()), ("notes.jsonl", whole.clone()),
        ("2026-11-05.jsonl", but("v", json!(2))), ("2026-11-06.jsonl", "{\"v\":1,\"at\":\"2026-11-06\",\"note\":\"mine\"}\n".into()),
        ("2026-11-07.jsonl", but("at", json!("2026-11-07"))), ("2026-11-08.jsonl", but("at", json!("2026-11-08T08:00:00.000Z")).replace(&id, "7")),
        ("2026-11-09.jsonl", but("at", json!("2026-11-09T08:00:00Z"))), ("2026-11-10.jsonl", but("at", json!("2026-11-10T08:00:00.000Z")).replace("\"click\"", "null")), ("actions.lock", String::new())]
        .map(|(name, text)| aged(actions.join(name), &text, old));
    let whole = aged(actions.join("2026-11-05.jsonl.whole"), &whole, old);
    assert!(!is_day(&whole) && { let day = actions.join("shots/2026-11-05.jsonl"); fs::copy(&whole, &day).unwrap(); let is = is_day(&day); fs::remove_file(day).unwrap(); is }, "the entry itself is right");
    relay(&dir).prune();
    for path in gone.iter().chain([&day(old), &day(old - DAY)]) { assert!(!path.exists(), "{}", path.display()); }
    for path in theirs.iter().chain(&records).chain([&new, &day(recent)]) { assert!(path.exists(), "{}", path.display()); }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_in_the_way_of_a_write_stays() {
    let dir = temp("in-the-way");
    fs::create_dir_all(&dir).unwrap();
    let (temporary, path) = (dir.join(".control.json.1.0.tmp"), dir.join("control.json"));
    fs::write(&temporary, "mine").unwrap();
    assert!(write_through(&temporary, &path, b"{}").is_err());
    assert_eq!((fs::read_to_string(&temporary).unwrap().as_str(), path.exists()), ("mine", false));
    // One of its own goes when the write fails after it was made.
    fs::create_dir(&path).unwrap();
    assert!(write_through(&dir.join(".mine.tmp"), &path, b"{}").is_err());
    assert!(!dir.join(".mine.tmp").exists() && path.is_dir());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_clean_up_of_the_record_follows_no_link() {
    // `actions`, then only `shots`, leads to a folder of someone's, whatever is in it.
    for linked in ["actions", "actions/shots"] {
        let dir = temp(&format!("retention-{}", linked.len()));
        let elsewhere = dir.join("elsewhere");
        fs::create_dir_all(elsewhere.join("shots")).unwrap();
        fs::create_dir_all(dir.join(linked).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.join(linked)).unwrap();
        let old = fixed_time() - 15 * DAY;
        let entry = format!("{}\n", json!({"v":1,"id":record_id(old),"at":iso_time(old),"kind":"click"}));
        let shot = format!("{}-after.png", record_id(old));
        let kept = [aged(elsewhere.join(format!("{}.jsonl", &iso_time(old)[..10])), &entry, old), aged(elsewhere.join(&shot), "x", old), aged(elsewhere.join("shots").join(&shot), "x", old)];
        relay(&dir).prune();
        for path in &kept { assert!(path.exists(), "{linked}: {}", path.display()); }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn relays_writing_at_once_keep_every_line_whole() {
    let dir = temp("concurrent");
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let dir = &dir;
            scope.spawn(move || {
                let mut relay = relay(dir);
                for i in 0..40 {
                    let request = json!({"id":1,"method":"pressKey","params":{"app":"Fixture","session":format!("w{writer}"),"windowId":i,"key":"Return"}});
                    relay.handle_current(request, |_| Ok(action_response(i, json!({"state":"unverified"}), json!({}), &vec![b'x'; 4096]))).unwrap();
                }
            });
        }
    });
    let records = lines(&dir);
    assert_eq!(records.len(), 160);
    let mut ids: Vec<&str> = records.iter().map(|r| r["id"].as_str().unwrap()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 160);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn two_stops_at_once_both_count() {
    let dir = temp("control-lock");
    std::thread::scope(|scope| {
        for _ in 0..2 {
            let dir = &dir;
            scope.spawn(move || for _ in 0..25 { stop_all(dir, fixed_time()).unwrap(); });
        }
    });
    assert_eq!(read_control(&dir).unwrap().generation, 50);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_times_are_utc_with_milliseconds() {
    assert_eq!(iso_time(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso_time(fixed_time()), "2026-12-07T09:30:00.123Z");
    assert_eq!(iso_time(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29T00:00:00.000Z");
}

#[test]
fn test_builds_never_use_the_real_switch() {
    let dir = fixed_dir().unwrap();
    assert!(dir.starts_with(std::env::temp_dir()), "{}", dir.display());
}

#[test]
fn actions_carry_the_switch_so_the_helper_can_stop_between_steps_and_read_the_cursor_setting() {
    let dir = temp("step-control");
    let mut relay = relay(&dir);
    stop_all(&dir, fixed_time()).unwrap();
    resume(&dir, fixed_time(), |_| Ok(())).unwrap();
    for method in ["scroll", "drag", "typeText", "click", "setValue", "performSecondaryAction", "pressKey"] {
        let forwarded = RefCell::new(Value::Null);
        relay.handle_current(json!({"id":1,"method":method,"params":{"app":"Fixture","session":"s","elementIndex":1}}), |r| {
            *forwarded.borrow_mut() = r.clone();
            Ok(json!({"id":1,"ok":true,"result":{}}))
        }).unwrap();
        assert_eq!(forwarded.borrow()["params"]["stopControl"], json!({"path":dir.join(CONTROL_FILE),"generation":1}), "{method}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_stop_while_the_person_confirms_is_not_lifted_by_that_confirmation() {
    let dir = temp("resume-race");
    stop_all(&dir, fixed_time()).unwrap();
    let error = resume(&dir, fixed_time(), |_| { stop_all(&dir, fixed_time()).unwrap(); Ok(()) }).unwrap_err();
    assert!(!error.is_empty());
    assert_eq!(read_control(&dir).unwrap(), Control { stopped: true, stopped_at: json!("2026-12-07T09:30:00.123Z"), generation: 2 });
    resume(&dir, fixed_time(), |_| Ok(())).unwrap();
    assert!(!read_control(&dir).unwrap().stopped);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn refused_reads_of_protected_windows_are_recorded_but_ordinary_reads_are_not() {
    let dir = temp("read-refusals");
    let mut relay = relay(&dir);
    for (method, code) in [("getAppState", "shifu_protected"), ("listWindows", "app_blocked"), ("getAppState", "window_not_found")] {
        relay.handle_current(json!({"id":1,"method":method,"params":{"app":"dev.longado.shifu","session":"s"}}), |_| {
            Ok(json!({"id":1,"ok":false,"error":{"code":code,"message":"refused"}}))
        }).unwrap();
    }
    let records = lines(&dir);
    assert_eq!(records.len(), 2);
    assert_eq!((&records[0]["kind"], &records[0]["error"]), (&json!("get-app-state"), &json!({"code":"shifu_protected"})));
    assert_eq!((&records[1]["kind"], &records[1]["summary"]), (&json!("list-windows"), &json!("list windows")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn malformed_params_are_refused_without_bringing_the_relay_down() {
    let dir = temp("bad-params");
    let mut relay = relay(&dir);
    for params in [json!("text"), json!(3), json!([1])] {
        let response = relay.handle_current(json!({"id":1,"method":"scroll","params":params}), |_| panic!("dispatched")).unwrap();
        assert_eq!(response["error"]["code"], "invalid_request");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// A client from before `preparing` (still running, say an open MCP session) checks this relay before each call and
/// replaces any relay whose protocol is not 1, which ends the helper and every session's snapshots. Between a new
/// client's read and its indexed action, the old client's call must leave both alone.
#[test]
fn a_client_from_before_preparing_keeps_this_relay_and_the_new_clients_snapshot() {
    let dir = temp("mixed-versions");
    let mut relay = relay(&dir);
    // The helper's snapshots for the new client's session; stopping the relay ends the helper and them.
    let snapshots: RefCell<Vec<String>> = RefCell::default();
    let helper = |r: &Value| -> Result<Value, String> {
        Ok(match r["method"].as_str().unwrap_or("") {
            "getAppState" => { snapshots.borrow_mut().push("s1".into()); json!({"id":1,"ok":true,"result":{"snapshot":{"id":"s1","window":{"id":7}}}}) }
            "click" if snapshots.borrow().contains(&r["params"]["snapshotId"].as_str().unwrap_or("").to_string()) =>
                json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":7}}}),
            "click" => json!({"id":1,"ok":false,"error":{"code":"observe_first"}}),
            _ => json!({"id":1,"ok":true,"result":{"apps":[]}}),
        })
    };
    relay.handle_current(json!({"id":1,"method":"getAppState","params":{"app":"x","session":"new","windowId":7}}), helper).unwrap();
    // The old client, as on main: relayInfo, and `stop` unless the protocol is 1; then its read.
    let info = relay.handle(json!({"id":1,"method":"relayInfo","params":{}}), |_| panic!("forwarded")).unwrap();
    if info["result"]["relay"].as_u64() != Some(1) { snapshots.borrow_mut().clear(); }
    relay.handle_current(json!({"id":1,"method":"listApps","params":{"session":"old"}}), helper).unwrap();
    let click = relay.handle_current(json!({"id":1,"method":"click","params":{"app":"x","session":"new","windowId":7,"elementIndex":3,"snapshotId":"s1"}}), helper).unwrap();
    assert_eq!(click["ok"], true, "{click}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_preparing_read_refused_by_a_stop_is_left_to_the_caller_to_record() {
    let dir = temp("preparing");
    let mut relay = relay(&dir);
    let old = read_control(&dir).unwrap().generation;
    stop_all(&dir, SystemTime::now()).unwrap();
    resume(&dir, SystemTime::now(), |_| Ok(())).unwrap();
    for method in ["handshake", "listWindows"] {
        let refused = relay.handle(json!({"id":1,"method":method,"params":{"app":"x"},"stopGeneration":old,"preparing":true}), |_| panic!("forwarded")).unwrap();
        assert_eq!(refused["error"]["code"], "computer_stopped", "{method}");
        // The echo tells the caller this relay left the refusal to it.
        assert_eq!(refused["preparing"], true, "{method}");
    }
    assert!(lines(&dir).is_empty(), "{:?}", lines(&dir));
    // A protection refusal of a marked read is left to the caller too; the helper never sees the mark.
    let blocked = relay.handle(json!({"id":1,"method":"listWindows","params":{"app":"x"},"preparing":true}), |f| {
        assert!(f.get("preparing").is_none(), "{f}");
        Ok(json!({"id":1,"ok":false,"error":{"code":"app_blocked"}}))
    }).unwrap();
    assert_eq!((blocked["error"]["code"].clone(), blocked["preparing"].clone()), (json!("app_blocked"), json!(true)));
    assert!(lines(&dir).is_empty(), "{:?}", lines(&dir));
    // Not marked: recorded as the read it is, with no echo.
    let plain = relay.handle(json!({"id":1,"method":"listWindows","params":{"app":"x"},"stopGeneration":old}), |_| panic!("forwarded")).unwrap();
    assert!(plain.get("preparing").is_none());
    assert_eq!(lines(&dir).iter().map(|l| l["kind"].clone()).collect::<Vec<_>>(), [json!("list-windows")]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_relay_says_what_it_is_and_an_old_helper_gets_nothing_guarded() {
    let dir = temp("versions");
    let mut relay = relay(&dir);
    let info = relay.handle_current(json!({"id":1,"method":"relayInfo","params":{}}), |_| panic!("forwarded")).unwrap();
    assert_eq!(info["result"]["relay"], RELAY_PROTOCOL);
    assert_eq!(info["result"]["relay"], 1, "a CLI from before later features replaces any other");
    relay.helper_current = false;
    let refused = relay.handle_current(json!({"id":1,"method":"click","params":{"app":"x","session":"s","x":1,"y":1}}), |_| panic!("dispatched")).unwrap();
    assert_eq!(refused["error"]["code"], "feature_unsupported");
    // It would not protect Shifu's windows or password stores from reads either: only its handshake goes through.
    for method in ["getAppState", "listWindows", "listApps"] {
        let read = relay.handle_current(json!({"id":1,"method":method,"params":{"app":"x","session":"s"}}), |_| panic!("forwarded")).unwrap();
        assert_eq!(read["error"]["code"], "feature_unsupported", "{method}");
    }
    let handshake = relay.handle_current(json!({"id":1,"method":"handshake","params":{}}), |_| Ok(json!({"id":1,"ok":true}))).unwrap();
    assert_eq!(handshake["ok"], true);
    // Every refusal is recorded, the reads with their own kind and no images; the handshake is not a refusal.
    let records = lines(&dir);
    let kinds: Vec<&str> = records.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["click", "get-app-state", "list-windows", "list-apps"]);
    for record in &records {
        assert_eq!(record["error"], json!({"code":"feature_unsupported"}), "{record}");
        assert!(record["before"].is_null() && record["after"].is_null(), "{record}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_read_refused_for_missing_permission_is_recorded() {
    let dir = temp("permission-read");
    let mut relay = relay(&dir);
    let denied = json!({"id":1,"ok":false,"error":{"code":"permission_denied","message":"Accessibility permission is required"}});
    relay.handle_current(json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s","windowId":7}}), |_| Ok(denied.clone())).unwrap();
    let ordinary = json!({"id":1,"ok":false,"error":{"code":"window_not_found","message":"no window"}});
    relay.handle_current(json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s","windowId":8}}), |_| Ok(ordinary.clone())).unwrap();
    let records = lines(&dir);
    assert_eq!(records.len(), 1, "an ordinary failed read is not a refusal");
    assert_eq!((records[0]["kind"].clone(), records[0]["error"].clone()), (json!("get-app-state"), json!({"code":"permission_denied"})));
    assert!(records[0]["before"].is_null() && records[0]["after"].is_null());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_display_zoom_refused_until_grants_exist_is_recorded_once_without_images() {
    let dir = temp("zoom-grants");
    let mut relay = relay(&dir);
    let refused = json!({"id":1,"ok":false,"error":{"code":"needs_grants","message":"display-level zoom is off until per-task grants exist",
        "details":{"recovery":"window_capture"}}});
    relay.handle_current(json!({"id":1,"method":"zoom","params":{"display":1,"x":0,"y":0,"width":100,"height":100,"session":"s"}}),
        |_| Ok(refused.clone())).unwrap();
    let records = lines(&dir);
    assert_eq!(records.len(), 1);
    assert_eq!((records[0]["kind"].clone(), records[0]["error"].clone()), (json!("zoom"), json!({"code":"needs_grants"})));
    assert!(records[0]["before"].is_null() && records[0]["after"].is_null(), "{}", records[0]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_decided_by_the_cli_is_recorded_without_sending_anything() {
    let dir = temp("refuse-only");
    let mut relay = relay(&dir);
    for (method, code) in [("click", "computer_stopped"), ("pasteText", "user_active"), ("permissions", "computer_stopped")] {
        let refusal = relay.refuse(json!({"id":1,"method":method,"conversation":"claude-a","params":{"app":"x","session":"s","text":"Zebra-secret"}}), code);
        assert_eq!(refusal["error"]["code"], code);
        assert_eq!(refusal["result"]["recovery"]["nextStep"], "stop");
    }
    let records = lines(&dir);
    let kinds: Vec<&str> = records.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["click", "paste-text", "permissions"]);
    assert_eq!(records[2]["summary"], "open the permission window");
    assert!(records.iter().all(|r| r["conversation"] == "claude-a"));
    assert!(!everything_written(&dir).contains("Zebra"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_after_shot_belongs_to_the_window_that_was_observed() {
    let dir = temp("observed-window");
    let mut relay = relay(&dir);
    // The click closed window 7; the helper observed window 9 instead.
    let mut response = action_response(9, json!({"state":"unverified"}), json!({}), b"window nine");
    response["result"]["action"]["targetWindowId"] = json!(7);
    relay.handle_current(json!({"id":1,"method":"click","params":{"app":"F","session":"s","windowId":7,"x":1,"y":1}}), |_| Ok(response.clone())).unwrap();
    let click = |window: u64| json!({"id":1,"method":"click","params":{"app":"F","session":"s","windowId":window,"x":1,"y":1}});
    relay.handle_current(click(9), |_| Ok(action_response(9, json!({"state":"unverified"}), json!({}), b"again"))).unwrap();
    relay.handle_current(click(7), |_| Ok(action_response(7, json!({"state":"unverified"}), json!({}), b"seven"))).unwrap();
    let records = lines(&dir);
    assert_eq!(records[1]["before"], records[0]["after"], "window 9's next action starts from that image");
    assert!(records[2]["before"].is_null(), "window 7 has no image of its own");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn chords_are_read_the_way_the_helper_reads_them() {
    assert!(!key_enters_text(" cmd +a"), "Cmd-A with spaces is still a shortcut");
    assert!(key_enters_text("x+v+cmd"), "two keys: ambiguous, so text");
    assert!(key_enters_text("cmd+"), "an empty part: ambiguous, so text");
    assert!(!key_enters_text("Shift+Tab"));
    assert!(key_enters_text("ctrl+y") && key_enters_text("Control + Y"), "Control-Y yanks killed text");
    assert!(!key_enters_text("cmd+y"), "Command-Y is a command, not a yank");
}

#[test]
fn only_what_passed_the_relays_checks_is_marked_for_the_helper() {
    let dir = temp("relay-checked");
    let mut relay = relay(&dir);
    let forwarded = RefCell::new(Value::Null);
    relay.handle_current(json!({"id":1,"method":"click","params":{"app":"x","session":"s","x":1,"y":1,"relayChecked":"forged"}}), |r| {
        *forwarded.borrow_mut() = r.clone();
        Ok(json!({"id":1,"ok":true,"result":{}}))
    }).unwrap();
    assert_eq!(forwarded.borrow()["params"]["relayChecked"], true);
    stop_all(&dir, fixed_time()).unwrap();
    let refused = relay.handle_current(json!({"id":1,"method":"click","params":{"app":"x","session":"s","x":1,"y":1,"relayChecked":true}}), |_| panic!("forwarded")).unwrap();
    assert_eq!(refused["error"]["code"], "computer_stopped", "a caller's own mark changes nothing");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_older_client_without_a_stop_generation_gets_nothing_guarded_through() {
    let dir = temp("older-client");
    let mut relay = relay(&dir);
    // An older CLI waited for the person across a Stop and a Resume, then sends its queued click: the switch is
    // running again, but the click carries no generation to compare.
    stop_all(&dir, SystemTime::now()).unwrap();
    resume(&dir, SystemTime::now(), |_| Ok(())).unwrap();
    for request in [json!({"id":1,"method":"click","params":{"app":"Fixture","session":"s","x":1,"y":1}}),
                    json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s","briefForeground":true}})] {
        let refused = relay.handle(request, |_| panic!("dispatched")).unwrap();
        assert_eq!(refused["error"]["code"], "client_outdated", "{refused}");
        assert_eq!(refused["result"]["recovery"]["nextStep"], "stop");
    }
    assert_eq!(lines(&dir).len(), 2, "both refusals are recorded");
    // Background reads and the handshake still answer an older client.
    let read = relay.handle(json!({"id":1,"method":"getAppState","params":{"app":"Fixture","session":"s"}}), |_| Ok(json!({"id":1,"ok":true}))).unwrap();
    assert_eq!(read["ok"], true);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_screenshot_is_only_the_before_image_of_the_conversation_that_received_it() {
    let dir = temp("viewers");
    let mut relay = relay(&dir);
    // Two conversations that pass the same --session.
    let (mut read, seen) = read_window("shared", 7, b"seen by a");
    read["conversation"] = json!("claude-a");
    relay.handle_current(read, |_| Ok(seen.clone())).unwrap();
    let click = |conversation: &str, task: Value| json!({"id":1,"method":"click","conversation":conversation,"task":task,
        "params":{"app":"Fixture","session":"shared","windowId":7,"x":1,"y":1}});
    let done = |shot: &'static [u8]| move |_: &Value| Ok(action_response(7, json!({"state":"unverified"}), json!({}), shot));
    relay.handle_current(click("claude-b", Value::Null), done(b"b clicked")).unwrap();
    assert!(lines(&dir)[0]["before"].is_null(), "conversation b got a's screenshot");
    // The same conversation in another task is another view too; the reader itself gets its own image.
    relay.handle_current(click("claude-a", json!("t-2")), done(b"a in t-2")).unwrap();
    assert!(lines(&dir)[1]["before"].is_null(), "another task got the screenshot");
    relay.handle_current(click("claude-a", Value::Null), done(b"a clicked")).unwrap();
    let before = lines(&dir)[2]["before"].as_str().unwrap().to_string();
    assert_eq!(fs::read(dir.join("actions/shots").join(before)).unwrap(), b"seen by a");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_person_can_repair_a_switch_whose_stopped_field_is_malformed_but_a_newer_stop_still_wins() {
    let dir = temp("repair");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(CONTROL_FILE), r#"{"v":1,"stopped":"yes","stopGeneration":3,"overlay":false}"#).unwrap();
    assert!(read_control(&dir).is_err(), "a malformed switch counts as stopped");
    // A Stop while the person confirms is not lifted by that confirmation.
    let racing = dir.clone();
    assert!(resume(&dir, SystemTime::now(), |_| { stop_all(&racing, SystemTime::now()).map(|_| ()) }).is_err());
    assert!(read_control(&dir).unwrap().stopped);
    assert_eq!(read_control(&dir).unwrap().generation, 4);
    fs::write(dir.join(CONTROL_FILE), r#"{"v":1,"stopped":"yes","stopGeneration":3,"overlay":false}"#).unwrap();
    resume(&dir, SystemTime::now(), |_| Ok(())).unwrap();
    let control = read_control(&dir).unwrap();
    assert!(!control.stopped);
    assert_eq!(control.generation, 3, "the generation is kept, so older requests stay cancelled");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_disconnects_keeps_the_outcome_in_the_record_but_no_image() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let dir = temp("disconnect");
    let mut relay = relay(&dir);
    let log = Rc::new(RefCell::new(Vec::new()));
    fn deliver_to(client: &mut UnixStream) -> impl FnOnce(&Result<Value, String>, bool) -> bool + '_ {
        move |result, _| match result {
            Ok(response) => writeln!(client, "{response}").and_then(|_| client.flush()).is_ok(),
            Err(_) => false,
        }
    }
    // A read the CLI never receives: the CLI's end closes while the helper works.
    let (mut relay_end, cli_end) = UnixStream::pair().unwrap();
    let (read, seen) = read_window("s", 7, b"undelivered read");
    let mut read = read;
    read["stopGeneration"] = json!(0);
    let helper_log = log.clone();
    relay.handle_then(read, |r| { helper_log.borrow_mut().push(r.clone()); drop(cli_end); Ok(seen.clone()) }, deliver_to(&mut relay_end)).unwrap();
    // A click whose response cannot be delivered either.
    let (mut relay_end, cli_end) = UnixStream::pair().unwrap();
    let click = json!({"id":1,"method":"click","stopGeneration":0,"params":{"app":"Fixture","session":"s","windowId":7,"x":1,"y":1}});
    relay.handle_then(click.clone(), |_| { drop(cli_end); Ok(action_response(7, json!({"state":"unverified"}), json!({}), b"undelivered click")) },
        deliver_to(&mut relay_end)).unwrap();
    let records = lines(&dir);
    assert_eq!(records.len(), 1);
    assert_eq!((records[0]["ok"].clone(), records[0]["kind"].clone()), (json!(true), json!("click")), "the outcome is recorded");
    assert!(records[0]["before"].is_null(), "the undelivered read became a before image");
    assert!(records[0]["after"].is_null(), "the undelivered screenshot was kept");
    assert!(!everything_written(&dir).contains("undelivered"));
    // The next click, delivered, has no before image from the undelivered click either.
    let (mut relay_end, _cli_end) = UnixStream::pair().unwrap();
    relay.handle_then(click, |_| Ok(action_response(7, json!({"state":"unverified"}), json!({}), b"seen")), deliver_to(&mut relay_end)).unwrap();
    let records = lines(&dir);
    assert!(records[1]["before"].is_null());
    assert!(records[1]["after"].is_string(), "a delivered screenshot is kept");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_action_whose_caller_disconnected_keeps_no_before_image_either() {
    use std::os::unix::net::UnixStream;
    let dir = temp("disconnect-before");
    let mut relay = relay(&dir);
    // The read was delivered: it would be the next click's before image.
    let (read, seen) = read_window("s", 7, b"delivered read");
    relay.handle_current(read, |_| Ok(seen.clone())).unwrap();
    // The click's caller is gone by the time the response is written.
    let (mut relay_end, cli_end) = UnixStream::pair().unwrap();
    let click = json!({"id":1,"method":"click","stopGeneration":0,"params":{"app":"Fixture","session":"s","windowId":7,"x":1,"y":1}});
    relay.handle_then(click, |_| { drop(cli_end); Ok(action_response(7, json!({"state":"unverified"}), json!({}), b"after")) }, |result, _| {
        use std::io::Write;
        writeln!(relay_end, "{}", result.as_ref().unwrap()).and_then(|_| relay_end.flush()).is_ok()
    }).unwrap();
    let records = lines(&dir);
    assert_eq!(records.len(), 1);
    assert!(records[0]["before"].is_null() && records[0]["after"].is_null(), "{}", records[0]);
    assert!(!everything_written(&dir).contains("delivered read"), "the before image was written");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_oversized_switch_is_refused_whole_even_if_it_starts_with_a_running_state() {
    let dir = temp("oversized");
    fs::create_dir_all(&dir).unwrap();
    let mut text = r#"{"stopped":false,"stopGeneration":0}"#.to_string();
    text.push_str(&" ".repeat(64 * 1024 - text.len()));
    fs::write(dir.join(CONTROL_FILE), &text).unwrap();
    assert!(read_control(&dir).is_ok(), "exactly at the limit is fine");
    text.push_str("garbage");
    fs::write(dir.join(CONTROL_FILE), &text).unwrap();
    assert!(read_control(&dir).is_err(), "the trailing bytes past the limit were not seen");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_record_names_exactly_the_requests_paused_while_the_person_types() {
    // observation pauses by foreground::changes_screen on every platform; the record's kinds are macOS-only.
    for method in ["click", "performSecondaryAction", "setValue", "typeText", "pasteText", "pressKey", "hotkey", "scroll", "drag",
        "getAppState", "getDesktopState", "zoom", "listApps", "listWindows", "handshake", "stop"] {
        assert_eq!(kind(method).is_some(), crate::computer::foreground::changes_screen(method), "{method}");
    }
}

#[test]
fn an_outdated_helper_is_not_asked_the_typing_question_and_nothing_is_recorded() {
    let dir = temp("typing-outdated");
    let mut relay = Relay::new(dir.clone());
    relay.helper_current = false;
    let answer = relay.handle(json!({"id":1,"method":"typingState","params":{"app":"x"},"conversation":"c"}), |_| panic!("forwarded")).unwrap();
    assert_eq!(answer["ok"], false);
    assert!(!dir.join("actions").exists(), "the question was recorded");
}

// ---------------------------------------------------------------------------------------------------------------
// Grants (PR D): checked by the relay just before each dispatch, as a release build does (`test_grant: None`).

use crate::computer::grants;

/// A relay that checks the grant files, at `fixed_time()` unless the test moves its clock.
fn checking_relay(dir: &Path) -> Relay {
    let mut relay = relay(dir);
    relay.test_grant = None;
    relay
}

/// The launch secret of conversation `name` in these tests.
fn launch_token(name: &str) -> String { grants::sha256_hex(&format!("launch {name}")) }

/// Asks as conversation `name` and has the person approve it; the tokens the caller presents.
fn approved(dir: &Path, name: &str, apps: &[&str], foreground: bool, duration: Duration) -> Vec<String> {
    launched(dir, name);
    let me = grants::Caller { name: name.into(), key: name.into() };
    let ask = grants::Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground, menubar: false, duration, reason: "test".into() };
    let asked = grants::request(dir, &me, &launch_token(name), None, &ask, fixed_time()).unwrap();
    grants::approve(dir, asked["result"]["requestId"].as_str().unwrap(), fixed_time()).unwrap();
    vec![launch_token(name)]
}

/// Shifu launched conversation `name` with `launch_token(name)`, in a fixture Shifu home with no task list.
fn launched(dir: &Path, name: &str) {
    grants::register_launch(dir, &launch_token(name), &dir.join("shifu-home"), name, None, fixed_time()).unwrap();
}

fn with_tokens(mut request: Value, tokens: &[String]) -> Value {
    request["grantTokens"] = json!(tokens);
    request
}

#[test]
fn a_caller_without_a_grant_sees_nothing_and_is_recorded() {
    let dir = temp("tokenless");
    let mut relay = checking_relay(&dir);
    let reads = [
        json!({"id":1,"method":"listApps","params":{"session":"s"}}),
        json!({"id":1,"method":"listWindows","params":{"app":"com.apple.TextEdit","session":"s"}}),
        json!({"id":1,"method":"getAppState","params":{"app":"com.apple.TextEdit","session":"s","windowId":7}}),
        json!({"id":1,"method":"getDesktopState","params":{"session":"s","noScreenshot":true}}),
        json!({"id":1,"method":"zoom","params":{"display":1,"x":0,"y":0,"width":10,"height":10,"session":"s"}}),
        json!({"id":1,"method":"click","params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1}}),
    ];
    for request in &reads {
        let refused = relay.handle_current(request.clone(), |r| panic!("sent to the helper: {r}")).unwrap();
        assert_eq!(refused["error"]["code"], "grant_required", "{request}");
        assert_eq!(refused["result"]["recovery"]["nextStep"], "request_grant");
    }
    let kinds: Vec<Value> = lines(&dir).iter().map(|l| l["kind"].clone()).collect();
    assert_eq!(kinds, [json!("list-apps"), json!("list-windows"), json!("get-app-state"), json!("get-desktop-state"), json!("zoom"), json!("click")]);
    // Tokens that hold no grant are no better; one of a waiting request says so.
    let refused = relay.handle_current(with_tokens(reads[0].clone(), &["0".repeat(64)]), |_| panic!("sent")).unwrap();
    assert_eq!(refused["error"]["code"], "grant_required");
    let me = grants::Caller { name: "a".into(), key: "a".into() };
    let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "x".into() };
    grants::request(&dir, &me, &launch_token("a"), None, &ask, fixed_time()).unwrap();
    let refused = relay.handle_current(with_tokens(reads[0].clone(), &[launch_token("a")]), |_| panic!("sent")).unwrap();
    assert_eq!((&refused["error"]["code"], &refused["result"]["recovery"]["nextStep"]), (&json!("grant_required"), &json!("wait_for_approval")));
    // The handshake (`capabilities`) needs no grant.
    let shook = relay.handle_current(json!({"id":1,"method":"handshake","params":{}}), |r| {
        assert!(r["params"]["grantScope"].is_null());
        Ok(json!({"id":1,"ok":true,"result":{}}))
    }).unwrap();
    assert_eq!(shook["ok"], true);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_granted_caller_reaches_the_helper_limited_to_its_apps_and_its_token_goes_nowhere() {
    let dir = temp("granted");
    let mut relay = checking_relay(&dir);
    let tokens = approved(&dir, "claude-a", &["com.apple.TextEdit", "com.apple.finder"], false, grants::DEFAULT_DURATION);
    let token = tokens[0].clone();
    let forwarded = RefCell::new(Vec::new());
    let helper = |r: &Value| { forwarded.borrow_mut().push(r.clone()); Ok(json!({"id":1,"ok":true,"result":{"apps":[]}})) };
    // A caller cannot widen the scope by writing it itself.
    let request = json!({"id":1,"method":"listApps","conversation":"claude-a","params":{"session":"s","grantScope":{"bundleIds":["com.1password.1password"]}}});
    relay.handle_current(with_tokens(request, &tokens), helper).unwrap();
    let click = json!({"id":1,"method":"click","conversation":"claude-a","params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1}});
    relay.handle_current(with_tokens(click, &tokens), helper).unwrap();
    // The display reads (also MCP's get_desktop_state and zoom) capture only the granted apps' windows.
    for read in [json!({"id":1,"method":"getDesktopState","params":{"session":"s","noScreenshot":true}}),
                 json!({"id":1,"method":"zoom","params":{"display":1,"x":0,"y":0,"width":10,"height":10,"session":"s"}})] {
        relay.handle_current(with_tokens(read, &tokens), helper).unwrap();
    }
    assert_eq!(forwarded.borrow().iter().map(|r| r["method"].clone()).collect::<Vec<_>>(),
        [json!("listApps"), json!("click"), json!("getDesktopState"), json!("zoom")]);
    for sent in forwarded.borrow().iter() {
        assert_eq!(sent["params"]["grantScope"], json!({"bundleIds":["com.apple.TextEdit","com.apple.finder"],"menubar":false}), "{sent}");
        assert!(!sent.to_string().contains(&token), "the helper got the token");
    }
    assert_eq!(lines(&dir).len(), 1, "the click is recorded");
    // The token is in no file the relay or the CLI writes: only the process's environment holds it.
    fn all(dir: &Path) -> Vec<(PathBuf, String)> {
        fs::read_dir(dir).into_iter().flatten().flatten().flat_map(|e| if e.path().is_dir() { all(&e.path()) } else {
            vec![(e.path(), String::from_utf8_lossy(&fs::read(e.path()).unwrap()).into_owned())] }).collect()
    }
    let holding: Vec<PathBuf> = all(&dir).into_iter().filter(|(_, t)| t.contains(&token)).map(|(p, _)| p).collect();
    assert!(holding.is_empty(), "{holding:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_foreground_needs_a_grant_that_says_so() {
    let dir = temp("grant-foreground");
    let mut relay = checking_relay(&dir);
    let background = approved(&dir, "a", &["com.apple.TextEdit"], false, grants::DEFAULT_DURATION);
    let foreground = approved(&dir, "b", &["com.apple.TextEdit"], true, grants::DEFAULT_DURATION);
    let ok = |_: &Value| Ok(json!({"id":1,"ok":true,"result":{}}));
    let asks = [
        json!({"id":1,"method":"click","params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1,"restoreWindow":true}}),
        json!({"id":1,"method":"click","params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1,"keepForeground":true,"restoreWindow":true}}),
        json!({"id":1,"method":"pasteText","params":{"app":"com.apple.TextEdit","session":"s","text":"hi"}}),
        json!({"id":1,"method":"getAppState","params":{"app":"com.apple.TextEdit","session":"s","briefForeground":true}}),
        json!({"id":1,"method":"getAppState","params":{"app":"com.apple.TextEdit","session":"s","foregroundFallback":true}}),
    ];
    for ask in &asks {
        let refused = relay.handle_current(with_tokens(ask.clone(), &background), |_| panic!("sent: {ask}")).unwrap();
        assert_eq!(refused["error"]["code"], "grant_scope", "{ask}");
        assert_eq!(relay.handle_current(with_tokens(ask.clone(), &foreground), ok).unwrap()["ok"], true, "{ask}");
    }
    let plain = json!({"id":1,"method":"click","params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1}});
    assert_eq!(relay.handle_current(with_tokens(plain, &background), ok).unwrap()["ok"], true);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_grant_revoked_or_expired_while_a_request_waits_for_the_person_stops_it() {
    let dir = temp("grant-wait");
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut helper = fake_helper(log.clone());
    let click = |tokens: &[String]| with_tokens(json!({"id":1,"method":"click","stopGeneration":0,
        "params":{"app":"com.apple.TextEdit","session":"s","elementIndex":3,"restoreWindow":true}}), tokens);

    // Revoked during the idle wait (`shifu computer revoke`, not a Stop: the generation is unchanged).
    let tokens = approved(&dir, "a", &["com.apple.TextEdit"], true, grants::DEFAULT_DURATION);
    let relay = RefCell::new(checking_relay(&dir));
    let revoke_dir = dir.clone();
    let gate = waiting_gate(move || { grants::revoke(&revoke_dir, grants::Which::Conversation("a"), fixed_time()).unwrap(); });
    let response = execute_gated(click(&tokens), &gate, |r, _| relay.borrow_mut().handle(r, &mut helper)).unwrap();
    assert_eq!(response["error"]["code"], "grant_revoked", "{response}");
    assert_eq!(response["result"]["recovery"]["nextStep"], "stop");

    // Expired during the wait.
    let tokens = approved(&dir, "b", &["com.apple.TextEdit"], true, Duration::from_secs(60));
    let now = Rc::new(Cell::new(fixed_time()));
    let mut relay = checking_relay(&dir);
    let clock = now.clone();
    relay.clock = Box::new(move || clock.get());
    let relay = RefCell::new(relay);
    let later = now.clone();
    let gate = waiting_gate(move || later.set(fixed_time() + Duration::from_secs(61)));
    let response = execute_gated(click(&tokens), &gate, |r, _| relay.borrow_mut().handle(r, &mut helper)).unwrap();
    assert_eq!(response["error"]["code"], "grant_expired", "{response}");

    let methods: Vec<String> = log.borrow().iter().map(|r| r["method"].as_str().unwrap().to_string()).collect();
    assert_eq!(methods, ["handshake", "handshake"], "the helper never received a click");
    let codes: Vec<Value> = lines(&dir).iter().map(|l| l["error"]["code"].clone()).collect();
    assert_eq!(codes, [json!("grant_revoked"), json!("grant_expired")], "both refusals are recorded");
    // Without either, the same click goes through.
    let tokens = approved(&dir, "c", &["com.apple.TextEdit"], true, grants::DEFAULT_DURATION);
    execute_gated(click(&tokens), &waiting_gate(|| {}), |r, _| relay.borrow_mut().handle(r, &mut helper)).unwrap();
    assert!(log.borrow().iter().any(|r| r["method"] == "click"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_read_that_prepares_an_action_is_checked_against_the_actions_grant_and_left_to_the_caller_to_record() {
    let dir = temp("preparing-grant");
    let mut relay = checking_relay(&dir);
    let prepared = |method: &str| json!({"id":1,"method":method,"conversation":"a","params":{"app":"com.apple.TextEdit","session":"s"},"preparing":true});
    // No grant: the handshake, the window list and the typing question that prepare an action are refused, with the
    // mark echoed, and nothing is recorded (the caller records the action once).
    for method in ["handshake", "listWindows", "typingState"] {
        let refused = relay.handle_current(prepared(method), |f| panic!("{f} reached the helper")).unwrap();
        assert_eq!((refused["error"]["code"].clone(), refused["preparing"].clone()), (json!("grant_required"), json!(true)), "{method}");
    }
    assert!(lines(&dir).is_empty(), "{:?}", lines(&dir));
    // A bare capability read needs no grant.
    let shook = relay.handle_current(json!({"id":1,"method":"handshake","params":{}}), |f| { assert!(f["params"]["grantScope"].is_null()); Ok(json!({"id":1,"ok":true,"result":{}})) }).unwrap();
    assert_eq!(shook["ok"], true);
    // With the grant they go out limited to its apps: the helper resolves the action's app within the scope, and its
    // refusal of one outside it (grant_scope) is the caller's to record too.
    let tokens = approved(&dir, "a", &["com.apple.TextEdit"], false, grants::DEFAULT_DURATION);
    let forwarded = RefCell::new(Vec::new());
    for method in ["handshake", "listWindows", "typingState"] {
        let answered = relay.handle_current(with_tokens(prepared(method), &tokens), |f| {
            forwarded.borrow_mut().push(f["params"]["grantScope"].clone());
            Ok(json!({"id":1,"ok":true,"result":{}}))
        }).unwrap();
        assert_eq!(answered["ok"], true, "{method}: {answered}");
    }
    assert!(forwarded.borrow().iter().all(|scope| *scope == json!({"bundleIds":["com.apple.TextEdit"],"menubar":false})), "{forwarded:?}");
    let outside = relay.handle_current(with_tokens(prepared("listWindows"), &tokens), |_| Ok(json!({"id":1,"ok":false,"error":{"code":"grant_scope"}}))).unwrap();
    assert_eq!(outside["preparing"], true);
    assert!(lines(&dir).is_empty(), "{:?}", lines(&dir));
    let _ = fs::remove_dir_all(&dir);
}

/// Two launches that share a conversation name (two Shifu homes) and a session: each is its own namespace at the
/// helper, and neither's screenshot becomes the other's "before" image.
#[test]
fn two_tokens_with_the_same_names_share_no_snapshot_or_before_image() {
    let dir = temp("same-names");
    let mut relay = checking_relay(&dir);
    let (a, b) = (grants::sha256_hex("launch of the workbench's"), grants::sha256_hex("launch of the desktop's"));
    let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "x".into() };
    for (token, home) in [(&a, "workbench"), (&b, "app")] {
        grants::register_launch(&dir, token, &dir.join(home), "claude-same", None, fixed_time()).unwrap();
        let me = grants::Caller { name: "claude-same".into(), key: "claude-same".into() };
        let asked = grants::request(&dir, &me, token, None, &ask, fixed_time()).unwrap();
        grants::approve(&dir, asked["result"]["requestId"].as_str().unwrap(), fixed_time()).unwrap();
    }
    let as_ = |token: &str, request: Value| with_tokens(request, &[token.to_string()]);
    let read = json!({"id":1,"method":"getAppState","conversation":"claude-same","params":{"app":"com.apple.TextEdit","session":"s","windowId":7}});
    let click = json!({"id":1,"method":"click","conversation":"claude-same","params":{"app":"com.apple.TextEdit","session":"s","windowId":7,"x":5,"y":6}});
    let seen = |shot: &[u8]| json!({"id":1,"ok":true,"result":{"snapshot":{"app":{"name":"TextEdit","pid":42},"window":{"id":7},
        "treeText":"1 text","truncation":{"truncated":false,"maxDepthReached":false}},"screenshot":{"format":"png","data":b64(shot)}}});
    let target = json!({"point":{"x":105.0,"y":206.0,"display":1}});
    // A reads its document; a caller-written namespace is replaced by the one of the token whose grant was checked.
    let mut namespaces = Vec::new();
    let mut forged = as_(&a, read.clone());
    forged["params"]["grantNamespace"] = json!(&grants::sha256_hex(&b)[..32]);
    relay.handle_current(forged, |f| { namespaces.push(f["params"]["grantNamespace"].clone()); Ok(seen(b"A's document")) }).unwrap();
    // B, same conversation and session names: another namespace, and no "before" from A's read.
    relay.handle_current(as_(&b, click.clone()), |f| { namespaces.push(f["params"]["grantNamespace"].clone());
        Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"B after")) }).unwrap();
    relay.handle_current(as_(&a, click.clone()), |f| { namespaces.push(f["params"]["grantNamespace"].clone());
        Ok(action_response(7, json!({"state":"unverified"}), target.clone(), b"A after")) }).unwrap();
    let ns = |token: &str| json!(&grants::sha256_hex(token)[..32]);
    assert_eq!(namespaces, [ns(&a), ns(&b), ns(&a)]);
    let records = lines(&dir);
    assert!(records[0]["before"].is_null(), "B saw A's screenshot as its before: {}", records[0]);
    assert!(!records[1]["before"].is_null(), "A's own read is its before");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_relay_looks_up_the_task_again_just_before_dispatch() {
    let dir = temp("task-at-dispatch");
    let home = dir.join("shifu-home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"One","agents":["a"]},{"id":"t-2","name":"Two","agents":[]}]}"#).unwrap();
    let mut relay = checking_relay(&dir);
    launched(&dir, "a");
    let me = grants::Caller { name: "a".into(), key: "a".into() };
    let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground: false, menubar: false, duration: grants::DEFAULT_DURATION, reason: "x".into() };
    let asked = grants::request(&dir, &me, &launch_token("a"), Some("t-1"), &ask, fixed_time()).unwrap();
    grants::approve(&dir, asked["result"]["requestId"].as_str().unwrap(), fixed_time()).unwrap();
    // As the CLI noted it when the command started; the relay reads the task from the launch record instead.
    let click = || with_tokens(json!({"id":1,"method":"click","conversation":"a","task":"t-1",
        "params":{"app":"com.apple.TextEdit","session":"s","elementIndex":1}}), &[launch_token("a")]);
    let ok = json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":7}}});
    assert_eq!(relay.handle_current(click(), |_| Ok(ok.clone())).unwrap()["ok"], true);
    // Moved to another task during the wait: the grant of the former one no longer holds, and nothing is sent.
    fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"One","agents":[]},{"id":"t-2","name":"Two","agents":["a"]}]}"#).unwrap();
    assert_eq!(relay.handle_current(click(), |_| panic!("sent after the move")).unwrap()["error"]["code"], "grant_scope");
    // The task list cannot be read now: not taken for "in no task".
    fs::write(home.join("tasks.json"), "{ not json").unwrap();
    assert_eq!(relay.handle_current(click(), |_| panic!("sent")).unwrap()["error"]["code"], "task_unknown");
    let codes: Vec<Value> = lines(&dir).iter().map(|l| l["error"]["code"].clone()).collect();
    assert_eq!(codes, [Value::Null, json!("grant_scope"), json!("task_unknown")]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_then_resume_voids_every_grant_approved_before_it() {
    let dir = temp("grant-stop");
    let mut relay = checking_relay(&dir);
    let tokens = approved(&dir, "a", &["com.apple.TextEdit"], false, grants::DEFAULT_DURATION);
    let list = || with_tokens(json!({"id":1,"method":"listApps","params":{"session":"s"}}), &tokens);
    assert_eq!(relay.handle_current(list(), |_| Ok(json!({"id":1,"ok":true,"result":{"apps":[]}}))).unwrap()["ok"], true);
    stop_all(&dir, fixed_time()).unwrap();
    resume(&dir, fixed_time(), |_| Ok(())).unwrap();
    let refused = relay.handle_current(list(), |_| panic!("sent")).unwrap();
    assert_eq!(refused["error"]["code"], "grant_revoked");
    // Even with revokedAt cleared by hand, the old generation keeps it void.
    let path = dir.join(grants::GRANTS).join(format!("{}.json", &grants::sha256_hex(&tokens[0])[..32]));
    let mut grant: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    grant["revokedAt"] = Value::Null;
    fs::write(&path, grant.to_string()).unwrap();
    assert_eq!(relay.handle_current(list(), |_| panic!("sent")).unwrap()["error"]["code"], "grant_revoked");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clipboard_shortcuts_need_the_foreground_grant() {
    for key in ["cmd+v", "Command+C", "CmdOrCtrl+X", " meta + v ", "v+cmd", "shift+c+command"] {
        assert!(needs_foreground_grant("pressKey", &json!({"key":key})), "{key}");
        assert!(needs_foreground_grant("hotkey", &json!({"key":key})), "{key}");
    }
    for key in ["v", "ctrl+v", "cmd+s", "cmd+shift+g", "shift+x"] {
        assert!(!needs_foreground_grant("hotkey", &json!({"key":key})), "{key}");
    }
    assert!(needs_foreground_grant("pasteText", &json!({})));
    assert!(!needs_foreground_grant("typeText", &json!({"key":"cmd+v"})));
}

/// As `approved`, for a grant that also includes the menu bar strip (`apps` may be none).
fn approved_menubar(dir: &Path, name: &str, apps: &[&str]) -> Vec<String> {
    launched(dir, name);
    let me = grants::Caller { name: name.into(), key: name.into() };
    let ask = grants::Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground: false, menubar: true,
        duration: grants::DEFAULT_DURATION, reason: "identify the menu bar icons".into() };
    let asked = grants::request(dir, &me, &launch_token(name), None, &ask, fixed_time()).unwrap();
    grants::approve(dir, asked["result"]["requestId"].as_str().unwrap(), fixed_time()).unwrap();
    vec![launch_token(name)]
}

#[test]
fn the_menu_bar_strip_needs_a_grant_that_includes_it_and_every_look_is_recorded() {
    let dir = temp("menubar");
    let mut relay = checking_relay(&dir);
    let strip = json!({"id":1,"method":"zoom","conversation":"claude-a","params":{"menubar":true,"session":"s"}});
    // A grant for apps does not reach the menu bar: refused before the helper, and recorded.
    let apps_only = approved(&dir, "claude-a", &["com.apple.TextEdit"], false, grants::DEFAULT_DURATION);
    let refused = relay.handle_current(with_tokens(strip.clone(), &apps_only), |r| panic!("sent to the helper: {r}")).unwrap();
    assert_eq!((&refused["error"]["code"], &refused["result"]["recovery"]["nextStep"]), (&json!("grant_scope"), &json!("request_grant")));
    // Nor does a caller without a grant.
    let refused = relay.handle_current(strip.clone(), |r| panic!("sent to the helper: {r}")).unwrap();
    assert_eq!(refused["error"]["code"], "grant_required");
    // A grant that includes it: the helper gets the menu bar in the scope (and no app), and the look is recorded too,
    // with no image kept.
    let menubar = approved_menubar(&dir, "claude-m", &[]);
    let sent = RefCell::new(Value::Null);
    let looked = relay.handle_current(with_tokens(json!({"id":1,"method":"zoom","conversation":"claude-m","params":{"menubar":true,"display":2,"session":"s"}}), &menubar), |r| {
        *sent.borrow_mut() = r.clone();
        Ok(json!({"id":1,"ok":true,"result":{"display":{"id":2},"screenshot":{"format":"png","data":b64(b"strip"),"displayId":2,"menubar":true}}}))
    }).unwrap();
    assert_eq!(looked["ok"], true);
    assert_eq!(sent.borrow()["params"]["grantScope"], json!({"bundleIds":[],"menubar":true}));
    // A helper that is lost meanwhile may have captured the strip already: recorded too.
    let lost = relay.handle_current(with_tokens(json!({"id":1,"method":"zoom","conversation":"claude-m","params":{"menubar":true,"session":"s"}}), &menubar),
        |_| Err("the helper did not answer".into()));
    assert!(lost.is_err());
    let recorded: Vec<Value> = lines(&dir).iter().map(|l| json!([l["conversation"], l["kind"], l["app"], l["summary"], l["ok"], l["error"]["code"], l["before"], l["after"]])).collect();
    assert_eq!(recorded, [
        json!(["claude-a", "zoom", "Menu bar", "look at the menu bar", false, "grant_scope", null, null]),
        json!(["claude-a", "zoom", "Menu bar", "look at the menu bar", false, "grant_required", null, null]),
        json!(["claude-m", "zoom", "Menu bar", "look at the menu bar of display 2", true, null, null, null]),
        json!(["claude-m", "zoom", "Menu bar", "look at the menu bar", false, "transport_error", null, null]),
    ]);
    // The strip is saved for the agent under screenshots/, like any screenshot; the action log keeps no copy.
    assert!(!dir.join("actions/shots").exists(), "the action log keeps no image of the menu bar");
    // A window or display zoom of the same grant is no look at the menu bar: its scope says no, and it is not recorded.
    relay.handle_current(with_tokens(json!({"id":1,"method":"zoom","params":{"display":1,"x":0,"y":0,"width":5,"height":5,"session":"s"}}), &apps_only),
        |r| { assert_eq!(r["params"]["grantScope"]["menubar"], false); Ok(json!({"id":1,"ok":true,"result":{}})) }).unwrap();
    relay.handle_current(with_tokens(json!({"id":1,"method":"zoom","params":{"display":1,"x":0,"y":0,"width":5,"height":5,"session":"s"}}), &apps_only),
        |_| Err("the helper did not answer".into())).unwrap_err();
    assert_eq!(lines(&dir).len(), 4);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn capabilities_report_the_menu_bar_only_to_a_caller_whose_grant_includes_it() {
    let dir = temp("menubar-capabilities");
    let mut relay = checking_relay(&dir);
    let helper = |can: bool| move |r: &Value| -> Result<Value, String> {
        Ok(json!({"id":r["id"],"ok":true,"result":{"supports":{"surfaces":{"menus":false,"menubar":can}}}}))
    };
    let shake = json!({"id":1,"method":"handshake","params":{}});
    let surface = |answer: Value| answer["result"]["supports"]["surfaces"]["menubar"].clone();
    // No grant, or one for apps only: not there, though the helper could.
    assert_eq!(surface(relay.handle_current(shake.clone(), helper(true)).unwrap()), json!(false));
    let apps_only = approved(&dir, "claude-a", &["com.apple.TextEdit"], false, grants::DEFAULT_DURATION);
    assert_eq!(surface(relay.handle_current(with_tokens(shake.clone(), &apps_only), helper(true)).unwrap()), json!(false));
    // A grant that includes it: there, when the helper can; also in the handshake the CLI sends to prepare a request.
    let menubar = approved_menubar(&dir, "claude-m", &["com.apple.TextEdit"]);
    assert_eq!(surface(relay.handle_current(with_tokens(shake.clone(), &menubar), helper(true)).unwrap()), json!(true));
    assert_eq!(surface(relay.handle_current(with_tokens(shake.clone(), &menubar), helper(false)).unwrap()), json!(false));
    let mut prepared = with_tokens(shake.clone(), &menubar);
    prepared["preparing"] = json!(true);
    assert_eq!(surface(relay.handle_current(prepared, helper(true)).unwrap()), json!(true));
    // Revoked (or Stop): gone again.
    grants::revoke(&dir, grants::Which::Conversation("claude-m"), fixed_time()).unwrap();
    assert_eq!(surface(relay.handle_current(with_tokens(shake, &menubar), helper(true)).unwrap()), json!(false));
    assert!(lines(&dir).is_empty(), "capability reads are not recorded");
    let _ = fs::remove_dir_all(&dir);
}

/// A request for `apps` from conversation `claude-r`, and its launch token.
fn asked(dir: &Path, apps: &[&str], foreground: bool, menubar: bool) -> (String, String) {
    let token = grants::new_token().unwrap();
    let ask = grants::Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground, menubar, duration: Duration::from_secs(3600), reason: "sort the holiday photos".into() };
    let me = grants::Caller { name: "claude-r".into(), key: "claude-r".into() };
    let asked = grants::request(dir, &me, &token, Some("t-1"), &ask, fixed_time()).unwrap();
    (asked["result"]["requestId"].as_str().unwrap().to_string(), token)
}

fn finder_only(id: &str) -> Option<String> { (id == "com.apple.finder").then(|| "Finder".to_string()) }

#[test]
fn an_answer_is_one_line_of_the_days_record_without_the_token_its_hash_or_the_reason() {
    let dir = temp("answered");
    let (id, token) = asked(&dir, &["com.apple.finder", "com.example.unknown"], true, false);
    let given = grants::approve(&dir, &id, fixed_time()).unwrap();
    answered(&dir, &given, true, finder_only, fixed_time()).unwrap();
    let (other, second) = asked(&dir, &[], false, true);
    let turned_down = grants::deny(&dir, &other, fixed_time()).unwrap().expect("it was waiting");
    answered(&dir, &turned_down, false, finder_only, fixed_time() + Duration::from_secs(1)).unwrap();
    assert_eq!(lines(&dir), [
        json!({"v":1,"id":id,"at":"2026-12-07T09:30:00.123Z","conversation":"claude-r","kind":"approved","answeredBy":"app",
            "apps":[{"bundleId":"com.apple.finder","name":"Finder"},{"bundleId":"com.example.unknown","name":null}],
            "foreground":true,"menubar":false,"durationSeconds":3600}),
        json!({"v":1,"id":other,"at":"2026-12-07T09:30:01.123Z","conversation":"claude-r","kind":"denied","answeredBy":"app",
            "apps":[],"foreground":false,"menubar":true,"durationSeconds":3600}),
    ]);
    let written = everything_written(&dir);
    for secret in [&token, &second, &grants::sha256_hex(&token), &grants::sha256_hex(&second), "holiday"] {
        assert!(!written.contains(secret), "the record holds {secret}");
    }
    // In the day's file, private like it, so the clean-up takes it with the actions of that day.
    let file = dir.join("actions/2026-12-07.jsonl");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    File::options().write(true).open(&file).unwrap().set_modified(fixed_time() - RETENTION - Duration::from_secs(60)).unwrap();
    relay(&dir).prune();
    assert!(!file.exists(), "an answer outlived the record's 14 days");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_answer_whose_line_cannot_be_written_says_so() {
    let dir = temp("answered-unwritable");
    fs::create_dir_all(&dir).unwrap();
    // A file stands where the record's folder goes.
    fs::write(dir.join("actions"), "in the way").unwrap();
    let (id, _) = asked(&dir, &["com.apple.finder"], false, false);
    let given = grants::approve(&dir, &id, fixed_time()).unwrap();
    assert!(answered(&dir, &given, true, finder_only, fixed_time()).is_err());
    assert_eq!(fs::read_to_string(dir.join("actions")).unwrap(), "in the way");
    let _ = fs::remove_dir_all(&dir);
}
