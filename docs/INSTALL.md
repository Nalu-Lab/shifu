# Installation and use

[Back to Shifu](../README.md)　[中文](INSTALL.zh-CN.md)

Shifu provides an [Apple Silicon preview package](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1) containing the app, matching CLI and setup instructions. Ordinary sessions need neither Rust nor tmux (the app carries its own tmux), and most agents install from the first-run screen; Claude and Codex can sign in from the first screen; other agents follow their own setup (StepFun and Qwen need an API key first, see the [StepFun](STEPFUN.md#english) and [Qwen](QWEN.md#english) guides). [Remote setup and pairing](REMOTE-RELAY.md) is only for connecting another Mac; a first install does not need it.

Use the download for ordinary sessions; source-build instructions are in the developer section below.

<!-- permission-mode: the one place that describes the permission mode; the site's install notes are generated from it. -->
**Permission mode:** Before your first conversation, Shifu asks once how agents may act, with Agent's own settings preselected; change it any time under Permissions in the new-task form. On the first-run screen this is the No confirmation switch, off by default (Agent's own settings) and saved when you press Start; if you skip that screen, Shifu asks before the first agent starts. With Agent's own settings, Shifu adds no approval-bypass flags and your agent's own configuration decides when it asks. Upgrades are not asked and keep their setting (0.4.3 and earlier default to no confirmation if it was never changed).
<!-- /permission-mode -->

With no confirmation, Claude, Codex, CodeBuddy, Kimi, Qwen Code and opencode start with flags such as `--dangerously-skip-permissions`, `--dangerously-bypass-approvals-and-sandbox` and `--yolo` (opencode with `--auto`, which still honours rules you explicitly deny). After a change, conversations started or resumed use the new setting; those already running keep the old one until you start them again (send or copy what you typed in their input box first; it is not kept). Antigravity's tool calls are approved automatically with no confirmation too. Pi and StepFun have no approval prompts: whatever you choose, they edit files and run commands without asking. opencode by default runs commands without asking too, until [its configuration file](AGENTS.md) says otherwise. Codex is also told, for that conversation only, that Shifu's own status hooks are trusted, so it does not ask you to review them; your own and a project's hooks still ask.

Agents you start in a terminal of your own (the `shifu` workbench, `shifu new` without `--task`, `shifu qwen`) have a setting of their own: `agent_permissions` in `~/.shifu/settings.json`, `"own"` or `"bypass"`. With nothing saved there each agent's own settings decide, except where an earlier version already started agents in a terminal and the app is not set to Agent's own settings: that keeps no confirmation. Versions before 0.4.40 could save `"bypass"` there by themselves although you had chosen Agent's own settings in the app, so if you have used these commands, look once, and change it to `"own"` if you did not choose it.

The app is signed with Apple's Developer ID and notarized by Apple, so macOS asks only once whether to open it. For upgrades from older versions, see [Upgrading](#upgrading).

## Quick start

If Shifu is already installed, start with [Upgrading](#upgrading). Download, copy to `~/Applications`, open, tick your projects and press Start: four steps to your first conversation. No Rust or tmux needed (the app carries its own tmux), and no need to install or sign in to an agent first: most agents install from the first-run screen; Claude and Codex can sign in from the first screen; other agents follow their own setup (StepFun and Qwen need an API key first, see the [StepFun](STEPFUN.md#english) and [Qwen](QWEN.md#english) guides). The window follows your system language by default; pick English or 中文 under Shifu → Language, and the CLI follows too.

<!-- cli-step: optional (the app in the linked release carries its CLI; scripts/release/check-docs.py checks this against the release tag) -->

### Option A: let your AI install it

Paste this into Claude Code or Codex:

```text
Install Shifu (https://github.com/Nalu-Lab/shifu) for me. Read README.md and docs/INSTALL.md first.
1. Confirm this is an Apple Silicon Mac and check which agents I have installed. Do not install tmux (the app carries its own); a missing or signed-out agent needs nothing up front: most agents install from Shifu's first screen; Claude and Codex can sign in from the first screen; other agents follow their own setup (StepFun and Qwen need an API key first, see their guides).
2. Download the ZIP and SHA256SUMS from release remote-v0.4.45-preview.1 (https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1), not any other release. Verify the download and extracted-file checksums. Use the packaged app and CLI by default; do not install Rust or build from source.
3. If Shifu is already installed, first have me do the following, and wait until I say it is done: send or copy the replies I typed and have not sent, in Shifu and on its phone page (without opening a conversation there to look for one), save a goal I am editing, and, if I have 0.4.34 or earlier, copy the computer-use screenshots I want to keep from ~/.shifu/computer/screenshots/ to a folder of my own outside ~/.shifu. Then follow the package instructions: copy (do not move) Shifu.app into ~/Applications (create the folder if it does not exist) and keep the extracted folder. The app carries its matching CLI for conversation status, notifications and the project manager, so nothing else is needed. Ask me whether I want shifu in a terminal; if so, install the package's bin/shifu to ~/.cargo/bin/shifu, add ~/.cargo/bin to the current shell PATH, verify shifu --help, and explain the full-path option for new terminals. For an existing installation, explain the brief quit needed for the upgrade and preserve the old app, CLI and sessions. Do not overwrite a running app.
4. Tell me that the package is notarized by Apple, so macOS only asks once whether to open it, and that: Before your first conversation, Shifu asks once how agents may act, with Agent's own settings preselected; change it any time under Permissions in the new-task form. Leave system security prompts to me. Configure StepFun, computer use, a remote relay or background follow-up only if I request them.
5. When it opens, the first screen finds agents and projects: let me tick the projects and decide on the No confirmation switch (off by default, which is Agent's own settings) before pressing Start. If Codex asks to review hooks on first launch (with Agent's own settings it does; with No confirmation it does not ask about Shifu's own), let me read them before deciding whether to trust them.
```

### Option B: install it yourself

1. Download the ZIP and `SHA256SUMS` from [release remote-v0.4.45-preview.1](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1). In the download folder, run `shasum -a 256 -c SHA256SUMS` and extract the ZIP once it says `OK`.
2. If Shifu is already installed, do what [Upgrading](INSTALL.md#upgrading) lists first, then quit it, compress the old `Shifu.app` in Finder as a backup and move it to the Trash (`ditto` over it would leave old files inside). **Copy** (do not move) `Shifu.app` to `~/Applications`: select it in Finder and press ⌘C, then ⌘V in `~/Applications`; or run `ditto Shifu.app ~/Applications/Shifu.app` in the extracted folder. If that folder does not exist yet, create it: `mkdir -p ~/Applications`, or press ⇧⌘H in Finder to open your home folder and make a new folder named `Applications`. Keep the extracted folder: installing the optional terminal `shifu` verifies all of it.
3. Open Shifu. The package is notarized by Apple, so macOS asks only once whether to open it.
4. The first screen finds the agents and projects on this Mac: tick your projects and press Start to get one task per project, with the first conversation open. If an agent is missing, press Install on that screen to run its installer in a Shifu terminal tab (on a Mac without Node.js, Shifu first downloads its own copy from nodejs.org into `~/.shifu/runtime` for agents installed with npm, with no admin password; a few only have an install link); Claude and Codex can sign in from the first screen with Sign In; other agents follow their own setup (StepFun and Qwen need an API key first, see the [StepFun](STEPFUN.md#english) and [Qwen](QWEN.md#english) guides). Or press Skip and use Add Project on the empty page later.

- Why your own `~/Applications` rather than `/Applications`: the app updates itself in place, and in `/Applications` an update may ask for an administrator password; a separately installed terminal `shifu` also looks in `~/Applications/Shifu.app` for the remote gateway.
- With Agent's own settings, Codex asks you to review its hooks on first launch; read them before deciding whether to trust them. With No confirmation, Codex does not ask about Shifu's own hooks.
- Shifu → Setup Checklist… shows what is missing at any time. [Remote setup and pairing](REMOTE-RELAY.md) is only for connecting another Mac.

<details>
<summary><strong>Use shifu in a terminal (optional)</strong></summary>

The app carries its matching CLI (`Shifu.app/Contents/Resources/bin/shifu`) for conversation status, notifications and the project manager, so nothing else is needed. Install a copy only to type `shifu` in a terminal, from the extracted package folder; the folder must be complete (`Shifu.app` copied out, not moved) for the checksum below to pass.

**With an older Shifu on this Mac,** do what [Upgrading](INSTALL.md#upgrading) lists before you update or restart it or install a newer `shifu` command.

Verify on its own first, and continue only when every line says `OK`:

```bash
shasum -a 256 -c SHA256SUMS
```

Then install the CLI. This block verifies again and changes nothing if verification fails; an existing `shifu` is copied and an existing `web` folder, which `shifu web` runs from, is renamed, so both stay as backups:

```bash
shasum -a 256 -c SHA256SUMS && (
  set -e
  mkdir -p "$HOME/.cargo/bin"
  if [ -e "$HOME/.cargo/bin/shifu" ]; then cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%Y%m%d%H%M%S)"; fi
  install -m 755 bin/shifu "$HOME/.cargo/bin/shifu"
  if [ -e "$HOME/.cargo/bin/web" ]; then mv "$HOME/.cargo/bin/web" "$HOME/.cargo/bin/web.before-$(date +%Y%m%d%H%M%S)"; fi
  ditto bin/web "$HOME/.cargo/bin/web"
)
export PATH="$HOME/.cargo/bin:$PATH"
```

- The terminal CLI uses your own tmux if you have one, otherwise the one inside `Shifu.app`; nothing to install.
- The PATH command applies to the current terminal. In a new terminal without that PATH setting, use `"$HOME/.cargo/bin/shifu"` or add that directory to your shell configuration.
- CLI only: `shifu` opens the workbench, `shifu new claude ~/proj` starts an agent, `shifu ls` lists sessions, `shifu agents` shows which agent CLIs this Mac has (add your own CLI in `~/.shifu/app/agents.json`, see [docs/AGENTS.md](AGENTS.md)), and `shifu jump` opens a waiting conversation. Agents started this way have [a permission setting of their own](INSTALL.md).

</details>

<details>
<summary>Build from source (developers)</summary>

Requires Rust and Node 20.19 or 22.12+.

**With an older Shifu on this Mac,** do what [Upgrading](INSTALL.md#upgrading) lists before you update or restart it or install a newer `shifu` command.

```bash
brew install tmux
git clone https://github.com/Nalu-Lab/shifu && cd shifu
[ ! -e "$HOME/.cargo/bin/shifu" ] || cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%Y%m%d%H%M%S)" &&
cargo install --path . --root "$HOME/.cargo"
cd app && npm install
npm run build:desktop -- --debug
# Open the app path printed by the build log in the managed .noindex cache
```

</details>

## Upgrading

**Before you update, quit or restart an older Shifu, or install a newer `shifu` command:**

- Replies and goals: 0.4.36 and earlier close without asking and lose them. Send every reply you typed and have not sent, or copy it to another app, and save a goal you are editing.
- The phone page: loading it again clears what is typed there, and so does signing out in 0.4.37 and earlier. Send or copy those replies first, also before you stop remote access. Do not open a conversation to look for a reply that is out of sight: the 0.4.40 notes say [how to get it back](UPDATES.md#0440-preview--december-27-2026).
- Computer-use screenshots: since 0.4.35 the app and the `shifu` command delete those older than 7 days for good. Coming from 0.4.34 or earlier, first copy the ones you want to keep from `~/.shifu/computer/screenshots/` to a folder of your own, outside `~/.shifu`.

From 0.4.4 on, Shifu updates itself from inside the app. 0.4.3 and earlier do not have this yet and need one last manual download: do the above, quit Shifu, back up the old `Shifu.app` and any separately installed CLI, replace `Shifu.app` as in Option B above (reinstall a separate CLI as in "Use shifu in a terminal"), then update in the app from then on.

0.4.4 and earlier need tmux installed separately; from 0.4.5 on the app carries its own. A tmux you already installed can stay: Shifu uses yours first and its own only when there is none.

- Soon after opening, and about once a day while it stays open, Shifu quietly checks for a new version. When there is one, a small card at the bottom left, beside the toolbar, shows the version and release notes: Update and Restart downloads it, checks its signature, replaces `Shifu.app` and opens it again (from 0.4.37 on, when a reply is typed and not sent, or a goal is not saved, it first says which, and installs nothing; earlier versions do not ask); Minimize tucks it into the update icon in the left toolbar for now. You can also check any time with Shifu → Check for Updates…, or with the update icon in the left toolbar when no card is up: the card appears at once, reading Checking for updates…, and the answer fills it (the new version, up to date, or the error with Try Again). It can be minimized while it waits; clicking again does not start a second check. A check with no answer within 30 seconds ends on the error, with Try Again. If a new version had already been found, a failed check offers that version instead of the error.
- Restarting does not interrupt work: agent conversations run in tmux, keep running while Shifu restarts, and reconnect when it opens again.
- Updates come only from published preview releases on GitHub Releases. The download is checked against Shifu's update key before anything is replaced; if it does not match, nothing is installed and the current app stays. Every release is signed by the same Apple Developer team, so permissions granted in macOS are kept; only the first update from 0.4.6 or earlier (Shifu's own certificate) asks once more for the Computer Use helper's. Keep `Shifu.app` somewhere you can write to, such as `~/Applications`; in `/Applications` an update may ask for an administrator password (when it cannot write there). Opened straight from Downloads or the extracted folder, macOS may run it from a read-only temporary location: move it to `~/Applications` first.
- Updated along with the app: its own CLI (`Shifu.app/Contents/Resources/bin/shifu`, used for status, notifications and the project manager), and, if you installed it, the Computer Use helper (`~/Applications/Shifu Computer Use.app`): the first time the new Shifu opens, it replaces the helper with the copy of the same version inside the app, keeps the previous one in `~/.shifu/computer/backups/`, and Accessibility and Screen Recording stay granted. On the first update from 0.4.6 or earlier the helper moves to Apple's notarized signature and Shifu says so once: turn Accessibility and Screen Recording back on for it in System Settings → Privacy & Security. A helper with a different signature (one you built from source) is left alone.
- Not updated automatically: a CLI installed separately at `~/.cargo/bin/shifu`. If you use it in a terminal, install it again from the same version's package (see "Use shifu in a terminal").
- To stop the automatic check, add `"update_check": false` to `~/.shifu/app/settings.json`; Check for Updates… in the menu still works.

## Shortcuts

| Key | Does |
|---|---|
| Cmd+N | New task |
| Cmd+T | Add an agent to the current task |
| Cmd+W | Close the current panel (the agent keeps running) |
| Cmd+J | Jump to the next agent in Waiting for you after the one in front: first the ones not opened yet (approvals, then questions, then finished results, the longest wait first in each), then the opened ones; starts over at the end |
| Cmd+, | Appearance |
| Double-click a tab | Rename the agent; leave it empty to go back to the topic name |
| × on a conversation tab | Open the End or Collapse menu. Collapse keeps the agent running; Undo brings the tab back. End asks for confirmation while work is active, then gives you five seconds to undo |

## Privacy

- Shifu provides no public hosted account and collects no telemetry. State, tasks and layouts stay on your Mac in `~/.shifu/app` (`~/.shifu` for the CLI). The local phone gateway listens on `127.0.0.1`; the new remote module can use your own HTTPS relay, with terminal data and requests in an end-to-end encrypted channel. Use a relay whose web client you trust. [Connection guide](REMOTE-RELAY.md).
- Hooks for Claude Code, Codex and CodeBuddy are passed as launch arguments to the processes Shifu starts. Shifu does **not** change your `~/.claude/settings.json` or `~/.codex/config.toml`.
- **Kimi is the exception**: Kimi only reads its own config file, so Shifu writes hooks into `~/.kimi-code/config.toml`. The rest of the file, your own hooks and comments included, stays as you wrote it, and it is backed up to `config.toml.before-shifu` before the first write. Kimi sessions started outside Shifu call these hooks too, but they do nothing when the session was not started by Shifu.
- Quotas: Claude's come from the data Claude hands to its statusLine (your own statusLine still shows as before); Codex's and CodeBuddy's are read from local session logs. Kimi's are queried using Kimi Code's current local login token without storing a separate copy. Antigravity usage comes from the signed-in `agy` CLI.
- **Antigravity** reads hooks only from `~/.gemini/config/hooks.json`; Shifu adds a `shifu-status` group there and keeps your other groups. An existing file is backed up to `hooks.json.before-shifu` before its first change.
- Shifu uses its own tmux socket (`shifu-app`, `shifu` for the CLI) and leaves your usual tmux alone.

## Known issues

- Only used on macOS (Apple Silicon). Linux and Windows are untried; notifications and drag and drop use macOS interfaces.
- Expired Kimi Code credentials prevent quota refreshes. Shifu keeps the last result until running Kimi refreshes its login.
- Phone access from outside the Mac requires a separately configured private network.
- Two optional local data sources are wired in: the progress page reads each project's `GOALS.md` and WorkBuddy's local tasks, and new-reply notifications first check a local judgement log from a tool called Jev. Without those files they are skipped.

## Build with us

**When many agents work at once, how does a person get called only when they are really needed?**

| If you like… | You could |
|---|---|
| Terminals and xterm.js | Search inside a terminal |
| Wiring up agents | Gemini CLI, Cursor CLI and others: adapt their hooks so their state shows in the sidebar |
| Cross-platform work | Notifications, drag and drop and packaging on Linux |
| Interaction design | How to order "waiting for you", when to notify and when not to interrupt |

Issues and pull requests are welcome.

## Development

To check a macOS bundle against its companion CLI before opening it, run `"/path/to/Shifu.app/Contents/MacOS/shifu-app" --source-version` and `/path/to/shifu version`. The two commands print the same fingerprint when their shared Rust source matches.

```bash
cargo test && scripts/dev/clippy.sh
cargo build --release && bash scripts/smoke.sh
cd app && npm test && npm run build
cd app/src-tauri && cargo test
cd app && SHIFU_APP_HOME="$HOME/.shifu-dev" SHIFU_APP_SOCKET=shifu-app-dev npm run tauri dev
```

One line each, in this order: CLI and hooks; smoke test: own socket, temp folder, fake agents; frontend tests and type check; app backend; dev mode, with a home and a tmux socket of its own.


Set `SHIFU_APP_HOME` and `SHIFU_APP_SOCKET` while developing so test data stays apart from the agents you are using.


StepFun additionally requires Node/Pi and a subscription key: [setup](STEPFUN.md#english). Update the app and matching CLI together ([what to save first](#upgrading)). The [autopilot script](AUTOPILOT.md#english) is not started by installation.

The download also provides the opencode and Pi agents (they appear in the new-conversation list once `opencode` / `pi` is installed; your own config and accounts are used and Shifu does not edit their config files, see [the agent table](AGENTS.md)), Aider, Goose, Amp, Cursor CLI, Factory Droid, GitHub Copilot CLI and Crush when installed, your own CLIs from `~/.shifu/app/agents.json`, [Qwen Code / Token Plan](QWEN.md#english), [scheduled daily-analysis catch-up](DAILY-ANALYSIS.md#english), and [worktree handoffs / session recovery](WORKSPACES.md). These are all included in the release package linked above.
