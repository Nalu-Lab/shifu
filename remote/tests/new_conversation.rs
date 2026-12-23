//! Another Mac starts a conversation on this one: the request goes through a relay, the gateway starts the agent, and
//! the agent runs with the `shifu` command that came with the gateway (#564). Everything is the test's own: the homes,
//! the relay and the gateway (each on a free local port), the pairing, the tmux server. `shifu` and `claude` are
//! stand-ins, so no agent runs.

#[path = "../../tests/common/mod.rs"]
mod common;

use common::test_dir::{TestDir, TmuxServer};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A relay or a gateway, ended with the test, passed or not.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The port a service says it listens on.
fn port(service: &Path) -> u64 {
    let read = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(service).ok()?).ok()?["port"].as_u64();
    wait_for(&service.display().to_string(), || read().is_some());
    read().unwrap()
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

#[test]
fn a_conversation_started_from_another_mac_runs_with_the_command_in_the_app() {
    let tmux = shifu::tmux::find_tmux_bin();
    let server = TmuxServer::new(tmux.clone(), format!("remote-new-{}", std::process::id()));
    let made = TestDir::new("remote-new");
    let root = made.path().canonicalize().unwrap();

    // This Mac: Shifu.app in a folder with a space and Chinese in its name, the gateway reached through a link, as the
    // app sets it up, and an outdated separate command, which ends at once.
    let home = root.join("home");
    let resources = home.join("My 应用/Shifu.app/Contents/Resources");
    let gateway = home.join(".shifu/remote/bin/shifu-remote");
    let stand_ins = root.join("bin");
    let project = root.join("project");
    for dir in [&resources.join("bin"), &resources.join("remote"), &home.join(".shifu/remote/bin"), &home.join(".cargo/bin"),
        &stand_ins, &project, &root.join("web"), &root.join("other-mac"), &home.join(".shifu/app"), &home.join(".shifu/remote/devices")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    // Copied by a process of its own: Linux does not run a file this one still has open for writing.
    let copied = Command::new("cp").arg(env!("CARGO_BIN_EXE_shifu-remote")).arg(resources.join("remote/shifu-remote")).status().unwrap();
    assert!(copied.success());
    std::os::unix::fs::symlink(resources.join("remote/shifu-remote"), &gateway).unwrap();
    let stays = "#!/bin/sh\necho started >> \"$0.ran\"\nexec sleep 600\n";
    let (in_app, separate) = (resources.join("bin/shifu"), home.join(".cargo/bin/shifu"));
    common::write_script(&in_app, stays);
    common::write_script(&separate, "#!/bin/sh\necho started >> \"$0.ran\"\nexit 1\n");
    common::write_script(&stand_ins.join("claude"), stays);
    std::fs::write(root.join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(home.join(".shifu/app/tasks.json"), serde_json::json!({"tasks": [{"id": "t-1", "name": "Test", "project": project, "agents": []}]}).to_string()).unwrap();

    let path = format!("{}:{}", stand_ins.display(), std::env::var("PATH").unwrap());
    let command = |shifu_home: &Path, args: &[&str]| {
        let mut command = Command::new(&gateway);
        common::clean_env(&mut command, &home);
        server.env(&mut command).env("PATH", &path).env("SHIFU_TMUX", &tmux).env("SHIFU_SOCKET", server.name())
            .env("SHIFU_HOME", shifu_home).env("SHIFU_REMOTE_HOME", home.join(".shifu/remote"))
            .args(args).stdin(Stdio::null());
        command
    };
    let here = |args: &[&str]| command(&home.join(".shifu/app"), args);
    let service = |args: &[&str]| Running(here(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let there = |args: &[&str]| command(&root.join("other-mac"), args).output().unwrap();

    let (web, key) = (root.join("web"), root.join("relay-key"));
    let (web, key) = (web.to_str().unwrap(), key.to_str().unwrap());
    let _relay = service(&["relay", "--port", "0", "--key-file", key, "--web-root", web]);
    let relay = format!("http://127.0.0.1:{}", port(&home.join(".shifu/remote/relay-service.json")));
    let linked = here(&["link", &relay, "--key-file", key]).output().unwrap();
    assert!(linked.status.success(), "{}", said(&linked));

    // The other Mac, paired: each side has the device's id and key.
    let network: serde_json::Value = serde_json::from_slice(&std::fs::read(home.join(".shifu/remote/network.json")).unwrap()).unwrap();
    let (id, secret) = ("a".repeat(32), "b".repeat(64));
    std::fs::write(home.join(format!(".shifu/remote/devices/{id}.json")),
        serde_json::json!({"id": id, "key": secret, "name": "Other Mac", "created": 1, "revoked": false}).to_string()).unwrap();
    std::fs::write(root.join("other-mac/remote-macs.json"),
        serde_json::json!([{"name": "This Mac", "relay": relay, "host": network["host"], "credential": {"id": id, "key": secret}}]).to_string()).unwrap();
    let _gateway = service(&["serve", "--port", "0", "--web-root", web]);
    wait_for("the gateway to answer through the relay", || there(&["agents"]).status.success());

    let created = there(&["new", "project", "claude"]);
    assert!(created.status.success(), "{}", said(&created));
    let ran = |command: &Path| std::fs::read_to_string(format!("{}.ran", command.display())).unwrap_or_default();
    wait_for("the conversation to start", || !ran(&in_app).is_empty() || !ran(&separate).is_empty());
    assert_eq!((ran(&in_app).as_str(), ran(&separate).as_str()), ("started\n", ""), "the command in the app starts it, not ~/.cargo/bin/shifu");
    let panes = server.tmux().args(["list-panes", "-a", "-F", "#{pane_dead}"]).output().unwrap();
    assert_eq!(said(&panes), "0\n", "one window, still open");
    // The hooks that report its status name the same command.
    let hooks = std::fs::read_to_string(home.join(".shifu/app/claude-hooks.json")).unwrap();
    assert!(hooks.contains(in_app.to_str().unwrap()) && !hooks.contains(".cargo/bin/shifu"), "{hooks}");
}
