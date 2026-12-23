//! The first thing the gateway says on a terminal's connection (`ready`) has the time its conversation was launched, as
//! its record does. The phone page connects again by name, and tells by it that the name is another conversation's by
//! now (#548, app/tests/phone-reply.test.mjs). Everything is the test's own: the home, the gateway, the tmux server.

#[path = "../../tests/common/mod.rs"]
mod common;

use common::test_dir::{TestDir, TmuxServer};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

/// The gateway, ended with the test, passed or not.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_terminal_says_when_its_conversation_was_launched_and_the_list_does_not() {
    let tmux = shifu::tmux::find_tmux_bin();
    let server = TmuxServer::new(tmux.clone(), format!("remote-ready-{}", std::process::id()));
    let made = TestDir::new("remote-ready");
    let home = made.path().canonicalize().unwrap();
    for dir in ["web", "remote", "app/agents"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join("web/index.html"), "<!doctype html>").unwrap();
    let mut gateway = Command::new(env!("CARGO_BIN_EXE_shifu-remote"));
    common::clean_env(&mut gateway, &home);
    server.env(&mut gateway).env("SHIFU_TMUX", &tmux).env("SHIFU_SOCKET", server.name())
        .env("SHIFU_HOME", home.join("app")).env("SHIFU_REMOTE_HOME", home.join("remote"))
        .args(["serve", "--port", "0", "--web-root"]).arg(home.join("web"));
    let _gateway = Running(gateway.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let started = Instant::now();
    let port = loop {
        let service = std::fs::read(home.join("remote/service.json")).unwrap_or_default();
        if let Some(port) = serde_json::from_slice::<Value>(&service).ok().and_then(|s| s["port"].as_u64()) {
            break port as u16;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "the gateway did not start");
        std::thread::sleep(Duration::from_millis(50));
    };
    let connect = || {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream
    };
    let origin = format!("http://127.0.0.1:{port}");
    let ask = |method: &str, path: &str, headers: &str, body: &str| {
        let mut stream = connect();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    let code = std::fs::read_to_string(home.join("remote/access-code")).unwrap();
    let signed_in = ask("POST", "/api/login", "Content-Type: application/json\r\n", &json!({ "code": code }).to_string());
    let cookie = signed_in.lines().find_map(|line| line.strip_prefix("set-cookie: ")).unwrap_or_else(|| panic!("{signed_in}")).split(';').next().unwrap();

    // The second is another conversation with the first one's name.
    for launched in [1000, 2000] {
        let session = shifu::app_session::session_name("claude-a");
        let pane = server.tmux().args(["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", &session, "sleep 600"]).output().unwrap();
        let pane = String::from_utf8(pane.stdout).unwrap();
        let record = json!({ "name": "claude-a", "kind": "claude", "command": "claude", "cwd": home, "status": "idle", "status_since": launched,
            "created_at": launched, "session_id": format!("s-{launched}"), "pane_id": pane.trim() });
        std::fs::write(home.join("app/agents/claude-a.json"), record.to_string()).unwrap();

        let mut request = format!("ws://127.0.0.1:{port}/api/terminal/claude-a").into_client_request().unwrap();
        request.headers_mut().insert("origin", origin.parse().unwrap());
        request.headers_mut().insert("cookie", cookie.parse().unwrap());
        let (mut terminal, _) = tungstenite::client(request, connect()).unwrap();
        let ready = loop {
            if let Message::Text(text) = terminal.read().unwrap() { break serde_json::from_str::<Value>(&text).unwrap() }
        };
        assert_eq!((&ready["type"], &ready["created_at"]), (&json!("ready"), &json!(launched)));
        drop(terminal);

        let list = ask("GET", "/api/agents", &format!("Cookie: {cookie}\r\n"), "");
        assert!(list.contains("\"claude-a\"") && !list.contains("created_at"), "{list}");
        assert!(server.tmux().args(["kill-session", "-t", &format!("={session}")]).status().unwrap().success());
    }
}
