# Connect to another Mac from local Shifu

[Back to Shifu](../README.md) · [中文](REMOTE-RELAY.zh-CN.md)

Your local Mac is the controller; the other Mac runs projects and agents. Both connect outward to the same HTTPS relay. The remote Mac needs no public inbound port or Tailscale installation. This provides agent terminal control, not a full remote desktop or file transfer.

## Download and first installation

Open the newest preview on the [releases page](https://github.com/Nalu-Lab/shifu/releases) and download its `Shifu-remote-v<version>-apple-silicon.zip`. This preview is for Apple Silicon Macs. It contains `Shifu.app`, the matching `bin/shifu`, an optional Computer Use helper, the follow-up script, bilingual setup instructions and file checksums. The app includes the remote gateway, web client and encryption component. Rust is not needed for ordinary sessions. [StepFun](STEPFUN.md) additionally needs Node/Pi and subscription-key setup; follow-up requires a reviewed [AUTOPILOT.md](AUTOPILOT.md) configuration and does not start on installation.

Install your chosen Claude Code or Codex separately, and sign into the agent on the remote Mac. Shifu carries its own tmux and uses it when none is installed. No agents, accounts, projects, sessions, machine identities or relay credentials are included.

**Before you update, quit or restart an older Shifu, or install a newer `shifu` command:**

- Replies and goals: 0.4.36 and earlier close without asking and lose them. Send every reply you typed and have not sent, or copy it to another app, and save a goal you are editing.
- The phone page: loading it again clears what is typed there, and so does signing out in 0.4.37 and earlier. Send or copy those replies first, also before you stop remote access. Do not open a conversation to look for a reply that is out of sight: the 0.4.40 notes say [how to get it back](UPDATES.md#0440-preview--december-27-2026).
- Computer-use screenshots: since 0.4.35 the app and the `shifu` command delete those older than 7 days for good. Coming from 0.4.34 or earlier, first copy the ones you want to keep from `~/.shifu/computer/screenshots/` to a folder of your own, outside `~/.shifu`.

1. Use an existing remote desktop connection or local access for initial setup. Download the ZIP and `SHA256SUMS` from the same release. Run `shasum -a 256 -c SHA256SUMS` in the download folder, then unzip.
2. Check that the Mac uses Apple Silicon. Run `shasum -a 256 -c SHA256SUMS` inside the extracted package to verify its files.
3. In Finder, copy (do not move) `Shifu.app` into your personal Applications folder (`~/Applications`). If Shifu is already installed, do what is listed above first, then quit the old app and back up both it and `~/.cargo/bin/shifu` before replacing them. Do not replace a running app.
4. To use the `shifu` command in your terminal, install the CLI the first time by running these commands inside the extracted package (the app carries its matching CLI, so skip this step if you only use the app):

   ```sh
   mkdir -p "$HOME/.cargo/bin"
   if [ -e "$HOME/.cargo/bin/shifu" ]; then cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%Y%m%d%H%M%S)"; fi
   install -m 755 bin/shifu "$HOME/.cargo/bin/shifu"
   ```

   The app uses its own bundled CLI first and then `~/.cargo/bin/shifu`; this does not require Rust.
5. Open the app. This package is signed with Apple's Developer ID and notarized by Apple; macOS asks once whether to open it. Initial launch, embedded component permissions and native input still need confirmation on the target Mac.
6. Install and sign into the chosen agent, then open a project in remote Shifu. When first starting Codex through Shifu, review its displayed hooks before deciding whether to trust them.

Shifu starts Claude/Codex with the permission setting you chose (in no-confirmation mode if you chose it, or if you upgraded from 0.4.3 or earlier and never changed it). Approved devices can enter input into remote agents and create sessions; what an agent can do depends on its login and runtime permissions. Use a dedicated test project for the first connection.

## Relay and pairing

Prepare an HTTPS relay reachable from both ends and its join credential. Your own server administrator supplies these; the repository and package do not provide a public relay account. For self-hosting:

```sh
npm --prefix app ci
npm --prefix app run build:remote
export SHIFU_RELAY_DOMAIN=relay.example.com
docker compose -f remote/compose.yaml up -d --build
```

These commands assume a dedicated server, your own domain and DNS, and available ports 80/443. With an existing HTTPS service, use the [shared-server instructions](../remote/deploy/README.md) instead of taking its ports. The Docker relay creates its credential at `/data/join-key` in its persistent volume. Transfer it to the remote Mac through your existing secure administration route; never put it in a URL, repository or public screenshot. Use a relay whose web client you trust.

1. **Remote Mac:** in Shifu's bottom bar, select “远程连接 → 允许其他设备访问本机…”. Enter your relay HTTPS URL and join credential, enable it and wait for “中继已连接”. Login startup is optional.
2. **Remote Mac:** select “配对设备” shortly before connecting. The pairing URL expires after ten minutes; share it only with your own controller.
3. **Local Mac:** select “远程连接”, enter a name and pairing URL, then “连接远程 Mac”. A controller does not need to enable inbound access to itself.
4. **Remote Mac:** review and approve “Shifu 控制端”. The local Mac can then select a remote session.

Each Mac generates its own identity; do not copy another machine's `~/.shifu` directory. “忘记” removes locally saved connection details; “撤销” on the remote host revokes that device. Keep your existing remote desktop connection for maintenance.

## Daily use

With this version on both Macs, connect locally and choose “新建会话”, select a registered remote project and installed Claude/Codex, then “创建并进入”. Register a project in remote Shifu first; install and sign into any missing agent. Model and thinking options use that remote CLI's defaults.

“断开并返回本机” closes the current connection. Tasks keep running while the remote Mac, tmux and agent remain running. Reconnection does not automatically resend input or repeat session creation. If an input or creation result is uncertain, inspect the terminal or refresh the session list first. A reboot, power loss or system sleep differs from a network disconnection and may end or suspend the process. Before you restart the remote Mac, send or copy what you typed in the agents' input boxes; it is not kept.

Keep the remote Mac running and online. The cup menu can keep it awake; closed-lid operation and unlocking, login and service recovery after reboot need separate confirmation on that machine.

## Preview limits

- Apple Silicon only; no Intel package.
- Remote logic has been exercised in isolation with test agents. Native first installation of the release package, real Claude/Codex TUIs, cross-country networking and native Chinese input still need confirmation on the target machines.
- iPhone/Safari and cellular network switching have not been tested. The older [local phone gateway](REMOTE.md) is still separate and does not establish completion of this phone workflow.
- Downloading and installing does not configure your relay, sign into agents or approve pairing automatically.
- This package targets remote agent coding. Prepare the independent computer-use helper separately using the [computer-use guide](COMPUTER-USE.md).

## CLI and MCP

Once a remote Mac is paired in the desktop app, the same computer can control it from the command line without switching or changing the local Shifu window:

| Command | Purpose |
|---|---|
| `shifu remote agents [--all]` | List remote sessions and their status (`--all` includes exited ones) |
| `shifu remote new <project> [claude\|codex]` | Start a session in an existing remote project |
| `shifu remote tell <session> <text…> [--done [s]]` | Send text and press Enter. It does not answer an approval: use `keys` for that (current Claude Code keeps the text as a message; in another agent Enter may approve). Unsent text in the session's own input box goes with it. `--done` waits until it stops and returns the screen |
| `shifu remote keys <session> <key…> [--done [s]]` | Press keys to answer prompts: enter esc tab up down left right space backspace ctrl-c or a single character |
| `shifu remote wait <session…> [--all] [--timeout s]` | Wait for one or more sessions to stop (needs reply, needs approval or exited) and return their screens |
| `shifu remote read <session>` | Read the current screen |
| `shifu remote close <session>` | Make the Claude or Codex agent in that session exit |

`shifu remote mcp` serves the same seven tools over stdio MCP. With the CLI from step 4 installed:

```
claude mcp add --scope user shifu-remote -- ~/.cargo/bin/shifu remote mcp
codex mcp add shifu-remote -- ~/.cargo/bin/shifu remote mcp
```

Codex times out tool calls fairly early by default; for long waits add `tool_timeout_sec = 3600` under `[mcp_servers.shifu-remote]` in `~/.codex/config.toml`.

Limits: `read` returns only the current screen, not earlier output; the remote protocol cannot delete records of exited sessions.
