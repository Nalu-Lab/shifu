//! What a phone or another Mac is told of a question an agent asks the person (`shifu ask --you`): it is on its
//! conversation's row, both in the gateway's own list and in the one that goes through a relay, until it is taken back.
//! Everything is the test's own: the homes, the relay and the gateway (each on a free local port), the pairing and the
//! tmux folder. The conversation is one that Shifu put to sleep, so no tmux server and no agent runs.

#[path = "../../tests/common/mod.rs"]
mod common;

use common::test_dir::{TestDir, TmuxServer};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A relay or a gateway, ended with the test, passed or not.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = found() { return value; }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The port a service says it listens on.
fn port(service: &Path) -> u64 {
    wait_for(&service.display().to_string(), || serde_json::from_slice::<Value>(&std::fs::read(service).ok()?).ok()?["port"].as_u64())
}

/// One request to the gateway on `port`, as its own page makes it: the head of the answer, and its body.
fn request(port: u64, line: &str, cookie: &str, body: &str) -> (String, String) {
    let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    write!(stream, "{line} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.to_string(), body.to_string())
}

#[test]
fn an_open_question_is_on_its_row_in_the_gateways_list_and_through_a_relay() {
    let server = TmuxServer::new(shifu::tmux::find_tmux_bin(), format!("remote-ask-{}", std::process::id()));
    let made = TestDir::new("remote-ask");
    let root = made.path().canonicalize().unwrap();
    let (home, other_mac, web) = (root.join("home"), root.join("other-mac"), root.join("web"));
    let (app, remote) = (home.join(".shifu/app"), home.join(".shifu/remote"));
    for dir in [&app.join("agents"), &app.join("asks"), &remote.join("devices"), &other_mac, &web] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(web.join("index.html"), "<!doctype html>").unwrap();
    for name in ["asks", "quiet"] {
        std::fs::write(app.join(format!("agents/{name}.json")), json!({"name": name, "kind": "claude", "command": "claude", "status": "exited",
            "status_since": 20, "cwd": "/work", "created_at": 1, "session_id": name, "asleep": true}).to_string()).unwrap();
    }
    let question = json!({"id": "ask-you-1-10", "question": "Ship it?\nToday?", "options": ["Yes, today", "<b>No</b>"], "at": 10});
    let mut record = json!({"asker": "asks", "asker_title": "Asks", "target_title": "you", "pid": 1, "you": true, "session": "asks", "person": 0});
    record.as_object_mut().unwrap().extend(question.as_object().unwrap().clone());
    std::fs::write(app.join("asks/ask-you-1-10.json"), record.to_string()).unwrap();

    let command = |shifu_home: &Path, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_shifu-remote"));
        common::clean_env(&mut command, &home);
        server.env(&mut command).env("SHIFU_SOCKET", server.name()).env("SHIFU_HOME", shifu_home).env("SHIFU_REMOTE_HOME", &remote)
            .args(args).stdin(Stdio::null());
        command
    };
    let service = |args: &[&str]| Running(command(&app, args).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let (web, key) = (web.to_str().unwrap(), root.join("relay-key"));
    let key = key.to_str().unwrap();
    let _relay = service(&["relay", "--port", "0", "--key-file", key, "--web-root", web]);
    let relay = format!("http://127.0.0.1:{}", port(&remote.join("relay-service.json")));
    assert!(command(&app, &["link", &relay, "--key-file", key]).output().unwrap().status.success());
    // The other Mac, paired: each side has the device's id and key.
    let network: Value = serde_json::from_slice(&std::fs::read(remote.join("network.json")).unwrap()).unwrap();
    let (id, secret) = ("a".repeat(32), "b".repeat(64));
    std::fs::write(remote.join(format!("devices/{id}.json")), json!({"id": id, "key": secret, "name": "Other Mac", "created": 1, "revoked": false}).to_string()).unwrap();
    std::fs::write(other_mac.join("remote-macs.json"),
        json!([{"name": "This Mac", "relay": relay, "host": network["host"], "credential": {"id": id, "key": secret}}]).to_string()).unwrap();
    let _gateway = service(&["serve", "--port", "0", "--web-root", web]);
    let gateway = port(&remote.join("service.json"));

    let code = std::fs::read_to_string(remote.join("access-code")).unwrap();
    let (head, _) = request(gateway, "POST /api/login", "", &json!({"code": code.trim()}).to_string());
    let cookie = head.lines().find_map(|line| line.strip_prefix("set-cookie: ")).expect(&head).split(';').next().unwrap().to_string();
    // The question of each row, by conversation: null for one that has no such field.
    let asks = |rows: &str| {
        let rows: Value = serde_json::from_str(rows).ok()?;
        Some(rows.as_array()?.iter().map(|row| (row["name"].as_str().unwrap().to_string(), row["ask"].clone())).collect::<std::collections::BTreeMap<_, _>>())
    };
    let own = || asks(&request(gateway, "GET /api/agents", &cookie, "").1).unwrap();
    let through_relay = || {
        let listed = command(&other_mac, &["agents", "--all", "--json"]).output().unwrap();
        listed.status.success().then(|| asks(&String::from_utf8(listed.stdout).unwrap())).flatten()
    };
    let expected = |ask: &Value| [("asks".to_string(), ask.clone()), ("quiet".to_string(), Value::Null)].into();
    assert_eq!(own(), expected(&question));
    assert_eq!(wait_for("the gateway to answer through the relay", through_relay), expected(&question));
    // Its agent takes it back.
    std::fs::write(app.join("asks/ask-you-1-10.withdrawn"), "{}").unwrap();
    assert_eq!(own(), expected(&Value::Null));
    assert_eq!(through_relay().unwrap(), expected(&Value::Null));
}
