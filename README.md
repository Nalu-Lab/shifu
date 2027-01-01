<p align="center"><img src="app/src-tauri/icons/128x128@2x.png" width="112" alt="Shifu"></p>

<h1 align="center">Shifu</h1>
<p align="center"><strong>Run a team of coding agents on your Mac. Shifu tells you which one needs you.</strong></p>
<p align="center">Claude Code, Codex, Kimi, Antigravity, opencode, Pi and more, each in its own real terminal, in one window.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/tested%20on-macOS-black" alt="tested on macOS">
  <img src="https://img.shields.io/badge/Rust%20%2B%20Tauri%202-orange" alt="Rust and Tauri 2">
  <img src="https://img.shields.io/badge/status-Alpha-orange" alt="status: Alpha">
</p>

<p align="center">
  <a href="https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1"><strong>Download preview</strong></a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#docs">Docs</a> ·
  <a href="README.zh-CN.md">中文</a>
</p>

<p align="center"><img src="docs/images/shifu-workspace-en.png" width="960" alt="Shifu with demo sessions: the sidebar lists the conversations under their projects, each with its state, and an amber bell counts those that wait for you; Claude Code, Kimi and Codex work on one task in split terminals."></p>
<p align="center"><sub>Shifu's own interface with demo sessions: the projects, terminal output and states are staged.</sub></p>

## Why Shifu

- **What needs you comes first.** When an agent stops for an approval or a reply, it moves to “Waiting for you”: the bell at the left edge counts it, amber when an approval is among them, and a click on the bell shows the list in place of the projects. An approval stays there until you answer it. A question leaves once you have read it: as you open its conversation, or, if it came while you were there, as you go on to another one; to keep questions until you answer them, turn off “Hide conversations I've read from Waiting for you” in Appearance. ⌘J jumps to the next one after the conversation in front: first the ones you have not opened (approvals, then questions, then finished replies), then the ones you have, starting over at the end.
- **Real terminals, untouched.** Each agent runs its own CLI with its own controls. Shifu adds status hooks, not a layer on top.
- **Closing the window stops nothing.** A dedicated tmux server owns the sessions. Reopen Shifu and your tasks and split layouts come back. With 0.4.36 or earlier, [save what you typed first](docs/INSTALL.md#upgrading).
- **Stays on your Mac.** No account, no telemetry. See [Privacy](#privacy).

Works with **Claude Code · Codex · Kimi · CodeBuddy · Antigravity · opencode · Pi**, plus optional **StepFun** and **Qwen Code**. Your own CLI can be added in [`agents.json`](docs/AGENTS.md).

> **Early version.** Primarily used on Apple Silicon Macs, available as an Apple Silicon preview package (signed with Apple's Developer ID and notarized by Apple) or source build. Before the first conversation Shifu asks once how agents may act, with each agent's own settings preselected. Only if you choose no-confirmation mode do Claude, Codex, CodeBuddy, Kimi, Qwen Code and opencode edit files and run commands without individual approval (upgrades keep their existing setting, see [permission mode](docs/INSTALL.md)); Antigravity's tool calls are then approved automatically too. Pi and StepFun have no approval prompts at all, opencode by default runs commands without asking, and agents you start with `shifu` in a terminal have a setting of their own. Read the [launch instructions](#quick-start) and [known issues](#known-issues) before installing.

## Quick start

If Shifu is already installed, start with [Upgrading](docs/INSTALL.md#upgrading). Download, copy to `~/Applications`, open, tick your projects and press Start: four steps to your first conversation. No Rust or tmux needed (the app carries its own tmux), and no need to install or sign in to an agent first: most agents install from the first-run screen; Claude and Codex can sign in from the first screen; other agents follow their own setup (StepFun and Qwen need an API key first, see the [StepFun](docs/STEPFUN.md#english) and [Qwen](docs/QWEN.md#english) guides). The window follows your system language by default; pick English or 中文 under Shifu → Language, and the CLI follows too.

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
2. If Shifu is already installed, do what [Upgrading](docs/INSTALL.md#upgrading) lists first, then quit it, compress the old `Shifu.app` in Finder as a backup and move it to the Trash (`ditto` over it would leave old files inside). **Copy** (do not move) `Shifu.app` to `~/Applications`: select it in Finder and press ⌘C, then ⌘V in `~/Applications`; or run `ditto Shifu.app ~/Applications/Shifu.app` in the extracted folder. If that folder does not exist yet, create it: `mkdir -p ~/Applications`, or press ⇧⌘H in Finder to open your home folder and make a new folder named `Applications`. Keep the extracted folder: installing the optional terminal `shifu` verifies all of it.
3. Open Shifu. The package is notarized by Apple, so macOS asks only once whether to open it.
4. The first screen finds the agents and projects on this Mac: tick your projects and press Start to get one task per project, with the first conversation open. If an agent is missing, press Install on that screen to run its installer in a Shifu terminal tab (on a Mac without Node.js, Shifu first downloads its own copy from nodejs.org into `~/.shifu/runtime` for agents installed with npm, with no admin password; a few only have an install link); Claude and Codex can sign in from the first screen with Sign In; other agents follow their own setup (StepFun and Qwen need an API key first, see the [StepFun](docs/STEPFUN.md#english) and [Qwen](docs/QWEN.md#english) guides). Or press Skip and use Add Project on the empty page later.

- Why your own `~/Applications` rather than `/Applications`: the app updates itself in place, and in `/Applications` an update may ask for an administrator password; a separately installed terminal `shifu` also looks in `~/Applications/Shifu.app` for the remote gateway.
- With Agent's own settings, Codex asks you to review its hooks on first launch; read them before deciding whether to trust them. With No confirmation, Codex does not ask about Shifu's own hooks.
- Shifu → Setup Checklist… shows what is missing at any time. [Remote setup and pairing](docs/REMOTE-RELAY.md) is only for connecting another Mac.

<details>
<summary><strong>Use shifu in a terminal (optional)</strong></summary>

The app carries its matching CLI (`Shifu.app/Contents/Resources/bin/shifu`) for conversation status, notifications and the project manager, so nothing else is needed. Install a copy only to type `shifu` in a terminal, from the extracted package folder; the folder must be complete (`Shifu.app` copied out, not moved) for the checksum below to pass.

**With an older Shifu on this Mac,** do what [Upgrading](docs/INSTALL.md#upgrading) lists before you update or restart it or install a newer `shifu` command.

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
- CLI only: `shifu` opens the workbench, `shifu new claude ~/proj` starts an agent, `shifu ls` lists sessions, `shifu agents` shows which agent CLIs this Mac has (add your own CLI in `~/.shifu/app/agents.json`, see [docs/AGENTS.md](docs/AGENTS.md)), and `shifu jump` opens a waiting conversation. Agents started this way have [a permission setting of their own](docs/INSTALL.md).

</details>

<details>
<summary><strong>Upgrading</strong></summary>

**Before you update, quit or restart an older Shifu, or install a newer `shifu` command:**

- Replies and goals: 0.4.36 and earlier close without asking and lose them. Send every reply you typed and have not sent, or copy it to another app, and save a goal you are editing.
- The phone page: loading it again clears what is typed there, and so does signing out in 0.4.37 and earlier. Send or copy those replies first, also before you stop remote access. Do not open a conversation to look for a reply that is out of sight: the 0.4.40 notes say [how to get it back](docs/UPDATES.md#0440-preview--december-27-2026).
- Computer-use screenshots: since 0.4.35 the app and the `shifu` command delete those older than 7 days for good. Coming from 0.4.34 or earlier, first copy the ones you want to keep from `~/.shifu/computer/screenshots/` to a folder of your own, outside `~/.shifu`.

From 0.4.4 on, Shifu updates itself: Shifu → Check for Updates…, plus a quiet check about once a day while it is open; Update and Restart does the rest while agent conversations keep running in tmux. The CLI inside the app and an installed Computer Use helper come along. 0.4.3 and earlier need one last manual download (Option B above), then update in the app from then on; 0.4.4 and earlier also need tmux installed separately, which the app carries from 0.4.5 on. Coming from 0.4.6 or earlier, the Computer Use helper needs Accessibility and Screen Recording granted once more. See [Upgrading in the install guide](docs/INSTALL.md#upgrading).

</details>

## How it works

| You… | Shifu… |
|---|---|
| Create a task and pick an agent, folder and model | Starts a session in its own tmux server and listens for that agent's state |
| Let an agent work until it stops for approval or a reply | Marks it in the sidebar, counts it on the bell at the left edge and lists it under “Waiting for you” |
| Press ⌘J, or click a waiting conversation | Opens its task and activates the original terminal |
| Drag a tab to the side or bottom of another panel | Puts terminals side by side or above each other, each keeping its own controls |
| Click a file path in a terminal | Open it in Shifu, the default app or Finder. Encoded names, Markdown links, quoted names with spaces or brackets, wrapped paths and terminal links that include this Mac's hostname all work. |
| Quit Shifu and reopen it | Finds the agents still running and restores tasks and split layouts. With 0.4.36 or earlier, [save what you typed first](docs/INSTALL.md#upgrading) |

**Desktop sidebar from the CLI.** Each folder (arrow) contains its tasks. Run `shifu tree` for their paths, IDs and conversation names. Inside a conversation, `shifu where --json` reports its task and working directory. To work in a subfolder while keeping a task under its parent, use two existing directories:

```sh
shifu task create Games --project ~/Workspace
shifu new codex ~/Workspace/game --task Games --project ~/Workspace
```

Creating the same named task again returns its ID. Use that ID with `--task` if names repeat. `shifu move <conversation> --task <ID>` changes membership without restarting the conversation or changing its directory. Verify with `shifu where <conversation>`. `shifu task rename <ID> <name>` renames a task and prints the old and new names; the sidebar shows it within a moment, with no window opening. Without `--task`, desktop launches keep their usual folder-based grouping. These commands need the Shifu app to have been opened at least once, and refuse after an older version of the app has rewritten the task list (to fix that, do what [Upgrading](docs/INSTALL.md#upgrading) lists, then quit the older app and open the newer one).

In a Shifu conversation, including Codex in **My Bots**, run `shifu tree` to find a regular task, then `shifu move --task <ID>` to move just this tab. Verify with `shifu where`. The bot stays pinned and its other conversations stay put. If you move its last tab, opening the bot starts a new conversation. The moved process keeps its original working directory. Outside Shifu, specify the conversation name.

`shifu end <conversation>` ends a conversation of the app and takes it off its task, as × then **End** does there; its tab closes without taking the keyboard. Conversations of the terminal workbench, which `shifu status` lists under a heading of their own, are not ended by it. A conversation can end only others in its own task, so a lead can close its finished helpers; from a terminal of your own you can end any in the app. It refuses, and says why, while the conversation is working, starting or waiting on you, holds a computer-use approval, or has undelivered messages, an unsent draft in its input box, or background tasks or scheduled wakeups. Those last two are known only as far as its agent reports them: processes it started, reported or not, end with it, as they do with **End**. Shifu reads the input box of Claude and Codex only, so a live conversation of any other agent is refused too; use **End** in the app for those, after sending or copying what you typed in the input box: End does not look at it. One whose tmux session holds other panes or windows is also refused, and **End** in the app closes those as well. The transcript, folder and workspace are kept, and so is a reply you typed for it in the app and did not send. If the agent has saved the session, the command prints how to resume it.

For Claude and Codex, `shifu end` and automatic sleep need to confirm the input box is empty. The command and the sleep log distinguish a possible draft, an unrecognized prompt and a terminal read failure without quoting your text. Check the input box before retrying. If all you see is the dim “Ask Codex to do anything” between two horizontal lines, make sure the CLI you ran is from Shifu 0.4.40 or later. A separately installed CLI does not update with the app.

The CLI works on its own too: `shifu` opens the workbench, `shifu new claude ~/proj` starts an agent, `shifu ls` lists sessions and `shifu jump` goes to the one that is waiting. Agents started this way have [a permission setting of their own](docs/INSTALL.md). Design notes in [Architecture](docs/ARCHITECTURE.md) (Chinese).

<details>
<summary><strong>Shortcuts</strong></summary>

| Key | Does |
|---|---|
| Cmd+N | New task |
| Cmd+T | Add an agent to the current task |
| Cmd+W | Close the current panel (the agent keeps running) |
| Cmd+J | Jump to a waiting conversation, approvals first |
| Cmd+, | Appearance |
| Double-click a tab | Rename the agent; leave it empty to go back to the topic name |
| × on a conversation tab | Open the End or Collapse menu. Collapse keeps the agent running; Undo brings the tab back. End asks for confirmation while work is active, then gives you five seconds to undo |

</details>

## Things to try

| Try | You'll see |
|---|---|
| Open two agents in one task, then drag one tab to the right edge | The two agents' terminals side by side |
| Click the bell, then another conversation under “Waiting for you” | Its task opens and its terminal becomes active. The list stays until you click the bell again, or the button above it, to go back to the projects |
| Read the rows under the projects | Bold means a conversation is in “Waiting for you”. A task with several conversations has a one-line heading. Hover over the folded heading to see who needs you or how the conversations are doing. A conversation that changed in the last 12 hours has a second line with its question or the start of its reply. A question that ended a reply, when something other than you began the next turn (a background task that finished, another conversation's message), stays there as “Asked earlier: …”, also after 12 hours, until you write in that conversation, press × beside it, or the agent ends a turn on a newer question to you. What the conversation waits on now comes first: during an approval, a menu of its own or a question asked with `shifu ask --you`, the line says that, and the earlier question is on hover. Hover for the full text, folder, branch and state. A folded project shows how many conversations are waiting |
| Go down “Waiting for you” with the pointer | **Needs you** has the approvals, then the questions; **Finished** has the turns that only tell you something. A question can be read whole in its row (its last 160 characters, when it is longer); everything else takes two lines at most. While the pointer is over the list, what is dealt with leaves its place empty and a conversation that comes to wait is shown once the pointer leaves, so no other row slides under it. Only a row that now asks something longer, or in which a press opened the reply field or said something, takes more room: the rows below it go down, and a press on them in that moment sends nothing. The number on the bell changes at once |
| Tap **Yes, go ahead** under a question from Claude or Codex, or point at a finished turn and tap **Continue** | The answer goes at once, to that turn only: if a new turn has started, or the list moved just before you pressed, nothing is sent and the row says so. A click in the first 0.6 seconds after **Continue** comes out under the pointer still opens the conversation. **No…** opens the reply field with the start filled in, so you add a reason before sending. Antigravity, permissions, multiple-choice questions and interrupted turns get no one-tap answers. |
| Choose **Mark all read** beside **Finished** | Every finished turn on the list counts as opened and leaves, in one press, and is no longer marked as new under the projects. Questions and approvals stay, and so does a turn that finishes as you press. |
| Answer a question an agent asked you with `shifu ask --you`, in its open chat under the terminal, from its row in “Waiting for you” or above the Answer drawer | Its question shows with one button per option (up to four; in the row a long one is cut, whole on hover) and an **Other…** field; the row and the drawer also have **Open**. You can also type the answer in the terminal, as ever: the buttons do not take the keyboard. What you have typed in **Other…** under a tab is still there when you come back to it. The question stays open until you answer it, write something in that conversation yourself, or the agent takes it back or asks a newer one; its row leaves once you have read it, as the next line says. While the agent works on something else, the row says so on hover. When the agent finishes another turn after you read the question, what it said shows below the question and its buttons. While an approval or the agent's own menu is up, only that shows; the question, and an answer you had started, are back once you have dealt with it. A tap answers that question only, as `shifu reply` would: if it was already answered or is no longer open, or the list moved under the pointer as you pressed, nothing is sent, the row says so, and it stays on the list. A question from an agent other than Claude or Codex, or one that is asleep, shows no buttons but **Open**: answer it in its terminal. When the question is settled another way, the agent that asked can take it back (`shifu ask --you --withdraw <id> [reason]`): it leaves the row, and a later answer is refused as withdrawn. |
| Keep the questions you have read but not answered in “Waiting for you” | Turn off **Appearance → Hide conversations I've read from Waiting for you** (on by default; it applies at once). While it is on, a question leaves once you open its conversation (its row, its tab, ⌘J or its notification). One that comes while you are already in that conversation leaves when you go on to another one, a new one (⌘T) included, unless you had no time to see it: it came less than 1.5 seconds before, while the window was in the background, or while a page such as Progress or the Setup Checklist covered it. One you open under such a page counts once the page is gone. The Dock badge, ⌘J and the daily notification leave a read question out at once; its row stays where it is while the pointer is over “Waiting for you” or the keyboard is in it. It comes back when the conversation has something new: another question, or a later turn that ended; approvals always stay. The conversation's own row in the sidebar still shows that it asks: open it to answer. While its tab is on screen, in any split, a question asked with `shifu ask --you` has its buttons under its terminal, read or not. To list a read reply again, right-click it and choose **Mark as Unread**. |
| Point at a row in “Waiting for you”, choose **Not now**, then **In an hour**, **This evening** (18:00, offered until 17:00) or **Tomorrow morning** (09:00 the next day; before 05:00, this morning) | The row leaves the list, the Dock badge and ⌘J until then, and comes back as not opened. A new wait from the same conversation shows at once. The snooze is kept in Shifu's home, so `shifu status` lists it under “Snoozed” and `shifu jump` skips it. The press is bound to the row under the pointer like the answer buttons. |
| Choose **Not now**, then **Done, let it rest**, on a finished turn that asks nothing | Its wait ends: the row leaves “Waiting for you”, the Dock badge and ⌘J, `shifu status` lists the conversation under “Idle”, and `shifu jump` skips it. Nothing is sent to the agent, it is not a sign-off, and the conversation goes to sleep as any finished one does. Its next turn shows as usual. Approvals, questions and `shifu ask --you` do not offer it; if the wait changed as you pressed, nothing is ended and the row says so. |
| See a task that awaits your sign-off in “Waiting for you” | Turn on **Appearance → Show sign-offs in the sidebar**. Hidden by default, these read-only rows take one line each (two in a narrow sidebar), newest first: the task, who signed and what they checked (whole on hover), and **Open**, which shows the task. Only the newest three are listed until **Show all N**. Sign in your own terminal with `shifu sign --master --task TASK-ID WHAT-YOU-CHECKED`, shown once above the rows. Hiding the rows preserves the records and leaves the Dock badge unchanged. |
| Leave waits unanswered for over a day | Once a day, at 09:00 (or when Shifu is first running after 09:00 that day), one notification: “N waits over a day old”. Snoozed waits, sign-offs and questions hidden once opened are not counted, and with none there is no notification. Clicking it opens the oldest wait, as ⌘J would; the notification itself brings no window forward. The day it went out is kept in Shifu's home, so a restart or a second window does not send it again. |
| Point at a finished Claude or Codex turn in “Waiting for you” and choose **Reply…** (under a question, **No…**: write over its start) | Type a single line of up to 200 characters. If the turn changes, Shifu stops the reply. Open the conversation for permissions, multiple-choice questions or an unconfirmed delivery. |
| Click “+” at the top left, then switch agents | One form for the project, agent, model and thinking level; the choices come from what is installed on this Mac |

<p align="center"><img src="docs/images/shifu-workflow.gif" width="960" alt="UI demo: split Claude Code and Codex, switch to a waiting conversation, then choose an agent for a new task."></p>
<p align="center"><sub>Recorded with an earlier version, in Chinese, with example sessions, terminal content and quotas.</sub></p>

## More you can do

Conversation search, quotas and process usage live in the same window. The rest is optional and set up only when you want it:

<details>
<summary><strong>Remote Macs, phone, browser and Computer Use, background follow-up and more</strong></summary>

| What you want to do | Where to start |
|---|---|
| Enter another Mac's agent terminals from local Shifu | [Remote setup and pairing](docs/REMOTE-RELAY.md), using your own HTTPS relay; remote sessions are grouped by task and searchable too (update the remote gateway for grouping) |
| Drive a remote Mac without opening a window | `shifu remote` lists sessions, sends messages, answers prompts and waits for an agent to finish; `shifu remote mcp` gives the same tools to Claude Code, Codex and other agents. [CLI and MCP](docs/REMOTE-RELAY.md#cli-and-mcp) |
| Return to a running session from your phone | [Phone access](docs/REMOTE.md), with a separately installed local service and private network |
| Let agents inspect and operate local windows | [`shifu computer`](docs/COMPUTER-USE.md), an independent macOS helper |
| Let agents inspect pages, operate elements and manage tabs | [`shifu browser`](docs/BROWSER-USE.md), the pinned official Playwright CLI; supports isolated browsers and explicit attachment to existing Chrome |
| Attach existing Chrome task tabs after one-time enablement | [Chrome bridge](docs/CHROME-BRIDGE.md), up to three exact bindings, no per-page click, with global pause |
| Let several agents research the web at once | [`shifu web`](docs/WEB-POOL.md): headless pages sized to free memory, queued when full, released by the agent when done |
| Keep long tasks running | [The cup menu](docs/STEAMCUP.md), with display modes, timers and closed-lid operation |
| See the overall state or relay a message | The project manager, an icon at the left edge; relaying still requires your explicit instruction |
| View daily analysis | Daily Analysis, an icon at the left edge, with your own data sources; [scheduling and missed-report catch-up](docs/DAILY-ANALYSIS.md#english) |
| Follow up on existing Codex sessions while away | [Bounded background follow-up](docs/AUTOPILOT.md#english), a script requiring reviewed goals, authorization and a deadline; also included in the preview package |
| Add the daily analysis, or give a task a lead the others report to (Team mode) | Turn on **Appearance → Show Team mode and the daily analysis** first (it is on already if you use either). Daily Analysis is then in My Bots, under **Add Bots**, and **Turn On Team Mode** on a task's menu |
| Add input to a working conversation and track actual batch outcomes | A durable input queue and receipt-based task progress, with stalled outcomes reported to the original controller. [Setup and limits](docs/AUTOPILOT.md#queued-input-and-outcome-progress-037-preview); needs the matching app and CLI ([before you update](docs/INSTALL.md#upgrading)) |
| Record Git worktree handoffs or restore an exited session | [`workspace` / `resume`](docs/WORKSPACES.md) |
| Use Bailian Token Plan with Qwen Code | [Qwen setup](docs/QWEN.md#english), requiring your own Qwen CLI and key |
| Use a Step Plan subscription with StepFun | [StepFun setup](docs/STEPFUN.md#english), with Node/Pi and your own key |
| Add an animal companion | Click the animal at the top of the sidebar (**My Bots**), then **Add Bots**. Choose a companion, or use Random Animal before deciding whether to add it. Its icon is then at the left edge; right-click it to rename or remove it |

</details>

## Docs

Guides marked (Chinese) are written in Chinese only.

| Topic | Guides |
|---|---|
| Install and update | [Install guide](docs/INSTALL.md) · [Updates](docs/UPDATES.md) · [macOS permissions across updates](docs/MACOS-PERMISSIONS.md) |
| Other Macs and your phone | [Remote setup and pairing](docs/REMOTE-RELAY.md) · [Phone access](docs/REMOTE.md) (Chinese) |
| Agents | [Agent table and your own CLIs](docs/AGENTS.md) · [Qwen Code](docs/QWEN.md#english) · [StepFun](docs/STEPFUN.md#english) |
| Browser and Computer Use | [`shifu computer`](docs/COMPUTER-USE.md) · [`shifu browser`](docs/BROWSER-USE.md) (Chinese) · [Chrome bridge](docs/CHROME-BRIDGE.md#english) · [`shifu web`](docs/WEB-POOL.md) (Chinese) |
| Long-running work | [Cup menu](docs/STEAMCUP.md) (Chinese) · [Background follow-up](docs/AUTOPILOT.md#english) · [Workspaces and session recovery](docs/WORKSPACES.md) · [Daily analysis](docs/DAILY-ANALYSIS.md#english) · [Progress page](docs/PROGRESS.md#english) |
| Development | [Contributing](CONTRIBUTING.md) · [Architecture](docs/ARCHITECTURE.md) (Chinese) · [First-run design notes](docs/ONBOARDING.md) (Chinese) · [Releasing](docs/RELEASING.md) · [Build caches](docs/BUILD-CACHE.md) · [Changelog](CHANGELOG.md) |

## Privacy

Shifu provides no public hosted account and collects no telemetry. State, tasks and layouts stay on your Mac in `~/.shifu/app` (`~/.shifu` for the CLI). It uses its own tmux socket (`shifu-app`, `shifu` for the CLI) and leaves your usual tmux alone.

<details>
<summary><strong>What Shifu touches for each agent, quotas, remote and background follow-up</strong></summary>

- Hooks for Claude Code, Codex and CodeBuddy are passed as launch arguments to the processes Shifu starts. Shifu does **not** change your `~/.claude/settings.json` or `~/.codex/config.toml`.
- **Kimi**: Kimi only reads its own config file, so Shifu writes hooks into `~/.kimi-code/config.toml`. The rest of the file, your own hooks and comments included, stays as you wrote it, and it is backed up to `config.toml.before-shifu` before the first write. Kimi sessions started outside Shifu call these hooks too, but they do nothing when the session was not started by Shifu.
- **Qwen Code**: configuration and sessions use an isolated `SHIFU_HOME/qwen` directory. Credentials come from the environment, an optional user-managed local file or a compatible vault; key values are not written into generated settings. [Setup](docs/QWEN.md#english).
- **opencode**: the status plugin lives in `SHIFU_HOME/opencode` and is loaded through `OPENCODE_CONFIG_CONTENT`, merged with your config; `~/.config/opencode` and a project's `.opencode/` are not edited. **Pi**: your own `pi`, extensions and models, plus one `--extension` (Shifu's status extension in `SHIFU_HOME/pi`).
- **Antigravity**: writes a `shifu-status` group in `~/.gemini/config/hooks.json`, keeping other groups. An existing file is backed up to `hooks.json.before-shifu` before its first update. Its tool hook approves calls only for an Antigravity that Shifu started in no-confirmation mode; elsewhere, including Antigravity run outside Shifu, it stays neutral and Antigravity asks as usual.
- Quotas: Claude's come from the data Claude hands to its statusLine (your own statusLine still shows as before); Codex's and CodeBuddy's are read from local session logs. Kimi's are queried using Kimi Code's current local login token without storing a separate copy. Antigravity usage comes from the signed-in `agy` CLI.
- The local phone gateway listens on `127.0.0.1`; the new remote module can use your own HTTPS relay, with terminal data and requests in an end-to-end encrypted channel. Use a relay whose web client you trust. [Connection guide](docs/REMOTE-RELAY.md).
- Optional background follow-up sends necessary conversation and artifact content to the current Codex model. State, dispatched messages and receipts remain in the private run directory. See [operation and stopping boundaries](docs/AUTOPILOT.md#english).

</details>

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
| Interaction design | How to order “Waiting for you”, when to notify and when not to interrupt |

Issues and pull requests are welcome; [CONTRIBUTING.md](CONTRIBUTING.md) describes how work moves from an issue to `main`.

<details>
<summary><strong>Build from source</strong></summary>

Requires Rust and Node 20.19 or 22.12+.

**With an older Shifu on this Mac,** do what [Upgrading](docs/INSTALL.md#upgrading) lists before you update or restart it or install a newer `shifu` command.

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

<details>
<summary><strong>Development</strong></summary>

```bash
cargo test && scripts/dev/clippy.sh
cargo build --release && bash scripts/smoke.sh
python3 tests/test_autopilot.py
cd app && npm test && npm run build
cd app/src-tauri && cargo test
cd app && SHIFU_APP_HOME="$HOME/.shifu-dev" SHIFU_APP_SOCKET=shifu-app-dev npm run tauri dev
```

One line each, in this order: CLI and hooks; smoke test: own socket, temp folder, fake agents; isolated controller fixtures, no live dispatch; frontend tests and type check; app backend; dev mode, with a home and a tmux socket of its own.


Developer build caches default to 8 GiB / 3 idle days; see [build-cache documentation](docs/BUILD-CACHE.md).

Set `SHIFU_APP_HOME` and `SHIFU_APP_SOCKET` while developing so test data stays apart from the agents you are using. The pictures of the sidebar, here and on the website, come from `node scripts/dev/pictures.mjs`, which draws the app's own page with staged sessions and opens no window.

</details>

## License

[MIT](LICENSE) © Yutai Lin. Third-party code and artwork are credited in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

The original SHIFU process plugin remains at [`process-plugin-final`](https://github.com/Nalu-Lab/shifu/tree/process-plugin-final).

## Also by the author

[OntoPoc](https://github.com/Longado/ontopoc) is an ontology tool for MCP / Claude: draft and check ontology definitions from business tables. [Docs](https://longado.github.io/ontopoc/).
