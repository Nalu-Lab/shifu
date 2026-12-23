# What Shifu can learn from other multi-agent workbenches

Eddie asked directly on 2026-12-18 for an agent that "aims to learn from Orca, tuttui or other platforms". This note
is the Scout's answer. It covers what other workbenches for several coding agents do that Shifu does not, or does
better, in the areas Eddie cares about, and ends with nine ranked ideas.

The note gives ideas only. No code, names, branding or screens are taken from any product. Every product choice is
left as an open question for Eddie (see [Open questions](#open-questions-for-eddie)), with a recommendation he can
take or leave.

> A second round on 2026-12-23 corrects seven points here, Tutti's notifications and phone app among them, and adds
> Pi, Herdr, T3 Code and Paradev (formerly Superset): [learn-from-pi-tutti-orca.md](learn-from-pi-tutti-orca.md).

## What was measured

### Where the waiting is now

One read-only snapshot of the running Shifu was taken with the decision queue's census script. It reads only
`shifu status`, and only counts are written here.

```sh
SHIFU_BIN=$HOME/Applications/Shifu.app/Contents/Resources/bin/shifu \
  python3 -I scripts/design/decision_queue_census.py --json        # 2026-12-18 08:32 UTC
$HOME/Applications/Shifu.app/Contents/Resources/bin/shifu status --json | python3 -c \
  'import json,sys,collections; d=json.load(sys.stdin); print(collections.Counter((r["status"], r.get("wait_kind")) for r in d), sum(1 for r in d if r.get("ask")))'
```

| Figure | 2026-12-15 ([decision-queue.md](decision-queue.md)) | 2026-12-18 |
|---|---|---|
| Conversations | 22 | 21 (4 running, 4 idle, 6 exited) |
| Waiting on Eddie, as `shifu status` counts it | 15 | 7 |
| ...finished turns that ask nothing (`wait_kind: turn_done`) | not measurable then | **7 of 7** |
| ...approvals, questions, or open `shifu ask --you` questions | 0 approvals; 5 replies ended on a question mark, which bounds nothing | 0 |
| Waits over a day old | 10 | 1 (the oldest 1.1 days) |
| Tasks awaiting his master sign-off | 8 | **10** |

What the snapshot says, from one sample only:

- **No question shows in the CLI.** `shifu status` lists no approval and no open `shifu ask --you` question. It does
  not show Codex questions the app reads from transcripts, so those were not counted.
- **What remains is catching up and accepting.** Seven conversations are `turn_done`, and ten tasks wait for his
  sign-off. `turn_done` is the CLI's classification: it also covers interrupted and some failed turns, so it does not
  mean each of the seven succeeded.
  How many of the seven he has already opened in the window is unknown: those marks live in the window
  (`app/src/waitingseen.ts`), which the CLI cannot see.
- **This is roadmap item 2, the "while you were away" view.** It is where the ranked ideas start.
- **The six exited conversations give no reason.** None of them was put to sleep by Shifu (the census's `asleep`
  count is 0). Whether each was ended on purpose or crashed is unknown
  ([#414](https://github.com/Nalu-Lab/shifu/issues/414) item 4).

### How the platforms were read

Four research agents (Opus) read public documentation, changelogs, GitHub issues and Hacker News threads. Two further
fact-check passes re-read the 14 claims the top ideas rest on: 9 were confirmed as stated, and 5 were corrected or
narrowed, as the text below says.

Orca 1.4.258, installed on this Mac and not running, was read through its CLI only:
- `orca --help`
- `orca agent-context --json` (328 commands)
- `orca skills get orchestration`

The CLI runs Electron in Node mode, and none of these commands opened a window. No product was installed, signed up
for or launched. A claim marked "not verified" rests on marketing copy alone. Features change fast; these sources were
read on 2026-12-18.

### What Shifu has already taken from Orca

[ONBOARDING.md](../ONBOARDING.md) took Orca's first-run agent detection, and the computer-use helper is forked from
Orca under its MIT licence ([COMPUTER-USE.md](../COMPUTER-USE.md)). Neither is repeated here.

## Which platforms, and why

**"tuttui"** is most likely **Tutti** by tutti-os, with moderate confidence (about two in three):
- No product is spelled "tuttui".
- Tutti is a desktop app for several agents ([README][tutti-readme]) with about 4,000 stars ([repo][tutti-repo]), and
  part of its user base writes in Chinese.
- It sits naturally next to Orca as a "platform".
- The other readings are a small Rust CLI also called tutti (about 135 stars, [README][tt-readme]) or terminal
  agent managers in general. The second reading is covered here by Agent of Empires, the busiest of those.

Each platform below was kept because it shows several agents side by side to one person who attends to them:

| Kept | Why |
|---|---|
| **Orca** (1.4.258 here; docs read for later versions) | Named by Eddie. The broadest workbench, and the one Shifu already borrows from. |
| **Tutti** (tutti-os) | The likely "tuttui". Its strength is coordination and acceptance of agents' work. |
| **Agent of Empires** | The most active terminal-based manager (v1.29.0, [releases][aoe-releases]). It is tmux-based like Shifu, has a phone web client, and has the most worked-out push rules. |
| **Conductor** | A Mac app for parallel agents in worktrees. In November 2026 it announced it was joining Meta and closing its Cloud service, then said it would keep developing Conductor ([announcement][cond-back]). It has the strongest review-and-merge flow. |
| **Nimbalyst** | It replaced Crystal in February 2026 ([repo][crystal]). Its attention model is closest to "Waiting for you". |
| **Codex app**, **Claude Code**, **Warp** | The agent makers' and a terminal maker's own answers to "many agents, one person". |

Left out:

| Product | Why it was left out |
|---|---|
| **Vibe Kanban** | Its company shut down in April 2026 and the project is "sunsetting" ([shutdown][vk-shutdown]). Its one idea worth keeping, batched diff comments, appears below from five other products. Its Hacker News launch is a warning: telemetry was on by default, and a later move to a required login drew [complaints][vk-login]. |
| **Sculptor** | It runs agents side by side, but documents no attention list, notifications or phone app ([settings][sculptor-settings]). |
| **Claude Squad** | No release since August, and users ask whether it is abandoned ([issues][squad-issues]). No attention or phone features. |
| **Small terminal managers** (tumuxi, tmai, Conduit, agent-manager, Agent Deck, the Rust tutti) | They add nothing beyond Agent of Empires. The Rust tutti's one useful idea, a failed login as a state, is credited in idea 3. |
| **Cursor's agents window and GitHub Agent HQ** | Only skimmed, a paragraph each: a gap in this note. Cursor 3 runs its agents locally, in worktrees, in the cloud or over SSH ([Cursor][cursor-3]). Agent HQ assigns an issue to Copilot, Claude or Codex, delivers draft pull requests and also has local sessions in VS Code ([GitHub][agent-hq]). Each is built around its own editor or GitHub, not around agent CLIs in terminals, which is why they were not read in full. |
| **T3 Code, Herdr, Superset** | Named on Hacker News as alternatives ([HN][cond-hn]). Not researched: a gap in this note. |

## Platforms by area

"Shifu today" is from this repository's README and docs.

Short labels used in the tables:
- **Waiting** is "Waiting for you".
- **Status** is `wait_kind`, the kind of wait that `shifu status` reports for each conversation.
- **Record** is the task record.
- **Daily nudge** is the 09:00 notification about waits over a day old.
- **Not now** is the snooze button on a waiting row.
- **Ready for review** is Claude Code's group for sessions with an open pull request that needs review or has failing
  checks; ordinary finished sessions go under Completed.

### Shifu, Orca, Tutti, Agent of Empires

| Area | Shifu today | Orca | Tutti (tutti-os) | Agent of Empires |
|---|---|---|---|---|
| Knowing what needs you | Waiting (approvals, questions, finished turns), ⌘J, Dock badge, one notification per wait, daily nudge. A crash gives no signal, and a failed turn has no state of its own ([#414](https://github.com/Nalu-Lab/shifu/issues/414) item 4). | Status dots and "Needs you" counts, a bell with unread items, Dock badge, mute per workspace ([notifications][orca-notif]). An experimental activity inbox ([activity][orca-activity]). | One "Control Center" listing conversations, approvals and running tasks ([README][tutti-readme]). No notifications documented. | Status from screen rules or agent hooks ([agents][aoe-agents]). Web push sent only after a wait has lasted a while ([push][aoe-push]). |
| Answering, desktop and phone | One tap for Yes or Continue, a Reply line, `ask --you` buttons, Not now. The phone web client goes over an end-to-end encrypted relay, sends keys or pasted text, and has no push. | Question cards answered with number keys, "Approve once" ([chat][orca-chat]). A beta phone app with approvals, replies and dictation ([mobile][orca-mobile]). Push per host ([notifications][orca-notif]). | Desktop only. The phone client is in progress, Android first ([mobile][tutti-mobile]). | Keys answer the first pending approval. Destructive approvals need an 800 ms hold. On the phone, a bar opens the oldest request ([controls][aoe-controls]). |
| Seeing what happened while away | A per-task "since you looked" line and the Record. Seen marks live in the window's local storage. | Finished turns in the activity inbox; read state syncs across paired devices; items that still need input cannot be cleared ([activity][orca-activity]). | Past conversations can be @-mentioned as context ([README][tutti-readme]). | Sessions keep running. No summary view found. |
| Several agents on one task | A lead and a drawer, `shifu tell` and `ask`, reports back, sign-offs. | Coordinator and workers, `ask` returns at once, decision gates. A worker's permission prompt goes to the coordinator, who may approve it only if the user allowed that. Experimental ([orchestration][orca-orch]). | `@Agent` to fork, delegate or hand off, passing a link and a chosen amount of context ([agents][tutti-agents]). Issue, Task and Run with dependencies ([issues][tutti-issues]). | Agents start sessions, send, wait and report to their parent over MCP, within reach levels. `request_access` asks the person to widen them ([MCP][aoe-mcp]). |
| Review and merge | Nothing in the app. | Diff line comments sent to the agent as one prompt ([annotate][orca-annotate]). Creates the PR, shows failed CI on the worktree, hands failures to an agent, merges ([GitHub][orca-github]). | "Agent claimed, auto checked, user accepted"; rework sends a task back ([issues][tutti-issues]). No diff or PR flow documented. | Diff against the branch point; inline comments batched into one prompt ([diff][aoe-diff]). |
| Onboarding | Scans agents and projects, asks about permissions once, Setup Checklist. | Imports `~/.claude`, `~/.codex` and Ghostty settings ([install][orca-install]). | A desktop download; creating a room needs an invite code ([README][tutti-readme]). | The first run opens New Session ([releases][aoe-releases]). |
| Input | xterm.js with workarounds for input methods (`app/src/imeinput.ts`) and dictation (`app/src/composition.ts`). A dropped file becomes a path, copied up to 100 MB (`app/src/drops.ts`). A reply box on the phone. | On-device dictation ([settings][orca-settings]). A dropped file becomes a path ([files][orca-files]). Input-method fixes still arriving ([1.4.310][orca-1310]). | "+" and @ add files ([README][tutti-readme]). | A dropped image becomes a path (v1.29.0). Many CJK and IME fixes ([issues][aoe-ime]). |
| Triggers | The daily analysis runs a script from launchd. Background follow-up for Codex (AUTOPILOT.md). | Cron or RRULE automations; a precheck command can skip a run, logged as skipped ([automations][orca-auto]). Bots started from Slack, GitHub or Linear, only while the computer is awake ([bots][orca-bots]). | Rules fire when a task completes or fails, capped by runs, tokens and chain depth ([agents][tutti-agents]). | "Suggested sessions" from GitHub review requests and failing checks. Auto-start is optional and capped ([suggested][aoe-suggested]). |

### Conductor, Nimbalyst, Codex app, Claude Code, Warp

| Area | Conductor | Nimbalyst | Codex app | Claude Code | Warp |
|---|---|---|---|---|---|
| Knowing what needs you | "Needs input" in the sidebar ([docs][cond-llms]), unread marks ([0.25.11][cond-unread]), completion sounds ([0.52.0][cond-sounds]), status groups ([0.35.0][cond-status]). No system notifications found. | Separate groups: Awaiting input, Running, Unread. "Mark all read" never answers anything. Notifies when you have stepped away ([agent window][nim-window]). | An Activity view of unread, running and waiting chats; alerts set per type ([notifications][codex-notif]). | Agent view puts sessions that need input at the top and notifies while it is open ([agent view][cc-agentview]). | Complete, Request and Error notifications; a mailbox with Unread and Errors filters and "Mark all as read"; only the parent agent notifies ([notifications][warp-notif]). |
| Answering, desktop and phone | iOS app paired by a single-use QR code, end-to-end encrypted: read, send, stop. No approvals or push documented ([remote][cond-remote]). | One prompt with several fields, the same on desktop and iOS ([prompts][nim-prompts]). Push only when away; a Lock Screen list ranked by how long each waited ([mobile][nim-mobile]). | ChatGPT phone app through a relay: approve commands, see diffs ([announcement][codex-anywhere]). Users ask for push on approvals ([forum][codex-push-req]). | Remote Control. Pushes are skipped while you type, and a presence file stops question and permission pushes while you are at the machine. Transcripts are stored on Anthropic's servers ([remote control][cc-remote]). | `/remote-control` gives a link a phone browser opens; viewers given edit access can approve commands, others only watch ([remote][warp-remote]). |
| Seeing what happened while away | A checkpoint before each reply in a private git ref ([checkpoints][cond-checkpoints]). | Each turn ends with a line of duration, files and lines changed ([agent window][nim-window]). | The scheduled-runs view acts as an inbox with unread marks ([automations][codex-auto]). | A model rewrites each session's one-line summary at the end of every turn ([agent view][cc-agentview]). "Waiting on you" and "Ready for review" ([projects][cc-projects]). | A panel of Working, Blocked, Failed and Success, filtered by source; unattended runs end as Blocked ([management][warp-manage]). |
| Several agents on one task | Agents create workspaces, message each other and set statuses ([0.95.0][cond-095]). | A lead starts teammates and waits for them ([teams][nim-teams]). | A thread runs locally or in its own worktree. Cloud best-of-N: not verified. | A coordinator splits work into threads. Telling it to proceed does not answer a thread's permission prompt ([projects][cc-projects]). | A tab and worktree per agent; `/orchestrate` for parent and child agents ([multiple agents][warp-multi]). |
| Review and merge | A Checks tab gathering CI, review comments and open todos, outstanding work that may block or discourage a merge; "Ship it" ([review][cond-review], [checks][cond-checks]). | Keep or revert each file, a merge button; a PR mode with checks ([worktrees][nim-worktrees]). | A review pane; line comments go back as a message ([review][codex-review]). | Desktop diff with "+" comments sent together; a PR card with CI and "merge when ready" ([desktop][cc-desktop]). | Several inline comments fixed in one pass ([blog][warp-agents3]). |
| Onboarding | A setup script per repository and a port per workspace ([first workspace][cond-first]). | Built-in sign-in and a guided quickstart ([quickstart][nim-quickstart]). | Imports setup from Claude Code and Cursor ([import][codex-import]). | `/mobile` shows a QR code to the app ([mobile][cc-mobile]). | The agent toolbar appears when it detects an agent ([notifications][warp-notif]). |
| Input | Attachments, @-files, on-device voice ([0.106.0][cond-0106]). | Dictation; Enter does not send while a CJK input method is composing ([releases][nim-releases]). | An input-method scrolling fix on Dec 17, in Codex CLI 0.179.0, not the desktop app ([changelog][codex-changelog]). | Files dropped on the desktop app, voice in beta ([desktop][cc-desktop]). A terminal input-method bug, since fixed ([#22853][cc-ime]). | Voice you review before it is sent, images, and a rich input editor on Ctrl+G, for Claude Code and Codex too ([voice][warp-voice]). |
| Triggers | From a GitHub or Linear issue; scheduled routines in its Cloud, whose status is unclear ([0.85.0][cond-085]). | Markdown automations on a schedule, only while the app is open ([automations][nim-auto]). | RRULE schedules; a thread automation comes back to the same chat ([automations][codex-auto]). | Cloud routines: schedule, an API call with text, GitHub events ([routines][cc-routines]). Desktop tasks: one catch-up run, skipped runs show why ([scheduled][cc-sched]). | Cron, Slack, Linear, GitHub and API starts for cloud agents ([triggers][warp-triggers]). |

### Where Shifu is already ahead

- **The phone channel is end-to-end encrypted.** Claude Code's Remote Control stores transcripts on Anthropic's servers
  ([remote control][cc-remote]). Neither OpenAI's pages nor Warp's say their relay is end-to-end encrypted.
- **Answers on the Mac are bound to the wait they answer.** An answer from Waiting is bound to a `wait_id` and
  cancelled if the screen changed. Agent of Empires' keys answer "the first pending approval"
  ([controls][aoe-controls]). The phone does not have this yet: it still sends raw keys and text, which decision
  queue step 7 is to fix.
- **"Not now" has no counterpart in the docs read.** The research found no snooze or quiet hours in Agent of
  Empires' push guide ([push][aoe-push]), which does not rule them out either.
- **There is no account and no telemetry.** Vibe Kanban's users objected to both ([HN][vk-hn], [issue][vk-login]).
- **Agents keep their real terminals.** Tutti drives Claude Code through its SDK instead
  ([architecture][tutti-sdk]).

## The ideas, ranked

The ranking weighs four things:
1. Eddie's roadmap order (decision queue, away view, fewer gates, input, triggers).
2. The snapshot above: finished turns and sign-offs are where the wait is now.
3. How many products converged on the same answer.
4. The risk to his rules.

**Size** is counted in pull requests: S is one; M is two or three; L needs its own plan first. **Risk to Eddie's rules**
covers three rules: his screen is his, nothing takes focus, and tests never touch the running Shifu. Every idea is
built and tested headless under `scripts/dev/isolated-test.sh`, with a temporary `SHIFU_HOME`. What only shows in the
real app goes under "Not verified".

| # | Idea | Serves | Size | Products it comes from |
|---|---|---|---|---|
| 1 | Finished work as its own unread list, with outcome lines, read state shared across Mac, phone and CLI | Away view (roadmap 2) | M | Orca, Nimbalyst, Claude Code, Warp, Codex |
| 2 | A sign-off card: the agent's claim kept apart from Eddie's acceptance, with "send back" | Away view, fewer gates (2, 3) | M | Tutti, Conductor, Claude Code, Orca |
| 3 | "Stuck" as a reason to need him: failed turns, expired logins, crashes | Decision queue (1) | S–M | Warp, Rust tutti, Orca, Claude Code |
| 4 | A compose box in front of the terminal for dictation, input methods and drops | Input (4) | M | Warp, Orca, Conductor, Nimbalyst |
| 5 | One yes that covers a scope: a lead may deny, and with his leave approve, its workers' prompts | Fewer gates (3) | M | Orca, Agent of Empires; Claude Code as a counter-example |
| 6 | Triggers with guard rails: precheck, one catch-up, suggestions before auto-start | Triggers (5) | L | Orca, Claude Code, Codex, Agent of Empires |
| 7 | Answering from the phone, then push only when he is away | Decision queue steps 7 and 8 (1) | L | Agent of Empires, Nimbalyst, Claude Code, Conductor |
| 8 | Line comments on a diff, sent back as one message | New (review and merge) | L | Orca, Agent of Empires, Claude Code, Codex, Warp, Conductor, Vibe Kanban |
| 9 | An archive with search, in place of delete | New (and the away view) | M | Orca, Conductor |

### 1. Finished work as its own unread list, with outcome lines

**What.** Waiting today mixes approvals and questions (things only Eddie can unblock) with finished turns (things to
read). The idea has four parts:
1. **Separate the finished turns.** They become their own "unread" group, in Waiting or in the per-task catch-up line.
   Each row says what came out: the agent's own closing line, which Shifu keeps today. A turn that stopped without
   one says "no closing line": `last_message` can still hold the previous turn's (`src/inbox.rs`), and must not be
   shown as this turn's result. It could add how long the
   turn ran and which files the turn changed. Shifu records neither today. Both need something kept at the turn's
   start: the time, and a baseline of the worktree to compare against, counting committed, staged and untracked
   files. That is to be designed; a plain `git diff` shows only unstaged edits, including ones the turn did not make.
   Teammates in one task share a folder (`Tasks::add_agent_via`), so a comparison shows the changes seen during the
   turn, theirs included. Crediting one agent needs its own worktree.
2. **Mark all read.** One "Mark all read" exists, and reading never counts as answering.
3. **One read state.** Read state lives in two places today: per-wait marks in the window's local storage
   (`app/src/waitingseen.ts`), and per-agent times in `seen.json` in the Shifu home (`app/src-tauri/src/seen.rs`). They
   become one store in the Shifu home, as the snooze already did. Then the Mac, the phone, `shifu status` and ⌘J
   agree, and a read on the phone cannot leave the Mac showing the conversation as new.
4. **"Done, let it rest."** Eddie's decision 9 of 2026-12-16 becomes the per-row form of "mark read". It is decided
   but not yet built.

**From.**
- Orca's activity inbox: read state syncs across paired devices, and "items that still need your input cannot be
  cleared". It is experimental ([activity][orca-activity]).
- Nimbalyst keeps Awaiting input, Running and Unread apart; "Mark all read" "does not approve requests or answer
  sessions that are awaiting input"; each turn ends with its duration and files changed ([agent window][nim-window]).
- Claude Code's agent view keeps Needs input apart from Completed, with a summary per row ([agent view][cc-agentview]).
  Its Projects overview keeps "Waiting on you" apart from "Ready for review" ([projects][cc-projects]).
- Warp has a mailbox with "Mark all as read" ([notifications][warp-notif]).

**Why first.** All 7 of today's waits are finished turns. Five products converged on keeping "to read" apart from
"to answer".

**Builds on.** The task record, "since you looked" ([since-looked.md](since-looked.md)), the snooze store and
`wait_kind`. New to store: the read marks, and each turn's start time if durations are shown.

**Risk to Eddie's rules.** Low. No window and no focus. Read marks move from local storage into the Shifu home; the
migration is tested on a temporary `SHIFU_HOME`. Changing who sits in Waiting changes documented behaviour (README
"Why Shifu"), so it waits for Q1.

**Open:** Q1, Q2.

### 2. A sign-off card: "the agent says done" is not "Eddie accepted"

**What.** Ten tasks wait for his master sign-off. Waiting lists them read-only, but only when its sign-off list is
turned on, which is off by default (`app/src/sidebarsignoffs.ts`). Whether the cards keep that switch is part of Q3.
The idea turns each one into a card with four parts:
1. **What was claimed.** The conversations' own signs.
2. **What was checked.** The checks, and their results.
3. **The linked pull requests.** Merged or not, the review verdict, and CI.
4. **The task's goal checklist.**

On the card, **Send back with a note** is a message only. The note goes to the lead through the guarded inbox, and
the card shows "sent back" until a conversation signs again. The sign-off state itself still changes only through
`shifu sign`: a master "changes requested" needs his authentication (`src/sign.rs`). A rework state of its own is part
of Q3. The guarded inbox delivers only to Claude and Codex (`enqueue_input` in `src/inbox.rs`), so a task led by
another agent gets Open instead of Send back.

Accepting stays as he decided on 2026-12-16: typed in his own terminal. Whether accept may become a button behind
macOS owner authentication is his question.

**From.**
- Tutti's acceptance ladder, "agent_claimed -> auto_checked -> user_accepted". The agent's claim "is only the
  executor's completion claim", and rework resets it ([issues][tutti-issues]).
- Conductor's Checks tab, which gathers CI, comments and open todos as outstanding work before a merge
  ([checks][cond-checks]).
- Claude Code's PR card with CI ([desktop][cc-desktop]).
- Orca's links from a workspace to its issues and PRs, with a red chip when checks fail ([GitHub][orca-github]).

**Why.** Sign-offs grew from 8 to 10 in three days. Roadmap item 2 names "sign-off as a button".

**Risk to Eddie's rules.** Medium. Owner authentication would put a system prompt on his screen when he presses the
button: his own action, but it cannot be tested headless. "Send back" alone needs no authentication. Signing from a
button reverses his decision 5 of 2026-12-16 and the guard in `src/sign.rs`, so it waits for Q3.

**Open:** Q3.

### 3. "Stuck" as a reason to need him

**What.** A conversation that cannot go on without him goes into Waiting under its own heading, with the reason and its
last lines, and sends one notification. That covers:
- a failed turn (an API error, a quota or rate limit);
- an expired login;
- a crash, or an unexpected exit after a restart;
- a launch that failed.

An End he chose himself is not listed.

**From.**
- Warp's Error notifications and Errors filter ([notifications][warp-notif]).
- Warp ends unattended runs as "Blocked" instead of waiting for ever ([management][warp-manage]).
- The Rust tutti treats `agent.auth_failed` and rate limits as states ([README][tt-readme]).
- Claude Code's agent view notifies when a session fails ([agent view][cc-agentview]).

**Why.** Six conversations are exited in today's snapshot, cause unknown. [#414](https://github.com/Nalu-Lab/shifu/issues/414)
item 4 found that a crash gives no signal and that a failed turn probably shows as a new reply.

**Risk to Eddie's rules.** Low. One more notification type changes the rule `app/src/notify.test.ts` pins (one notice
per wait).

**Open:** Q5.

### 4. A compose box in front of the agent's terminal

**What.** A native, multi-line text field for the conversation on screen, opened on demand, with the terminal staying
real behind it:
- Dictation, Chinese input methods, and file and image drops work in it as in any Mac text field.
- A dropped file becomes a path, as it does today.
- The text goes to the agent through the guarded inbox, as the Reply line already does. The inbox delivers only to
  Claude and Codex (`enqueue_input` in `src/inbox.rs`), so the box starts with those two. Other agents keep typing in
  the terminal until they get guarded delivery.
- The inbox saves a multi-line message, or one over 200 characters, to a file and types a one-line pointer to it
  (`src/inbox.rs`). So a long message reaches the agent only if it reads that file. Typing multi-line text literally
  is to be designed.

Two existing pieces are its small versions: the phone's reply box and the single-line Reply in Waiting.

**From.**
- Warp: voice "where you can review and edit before submitting", and a rich input editor on Ctrl+G, for Claude Code and
  Codex ([voice][warp-voice]).
- Orca: on-device dictation ([settings][orca-settings]) and drops into its composer ([chat][orca-chat]).
- Conductor: on-device voice on ⌥V ([0.106.0][cond-0106]).
- Nimbalyst: Enter does not send while a CJK input method is composing ([releases][nim-releases]).

**Why.** Eddie said dictation, Chinese input methods and file drops are what he actually hits. Shifu has patched
xterm.js case by case (`imeinput.ts`, `composition.ts`, #374, #398). Some input-method bugs live inside the agent's own
input, beyond any terminal host's reach: Claude Code had one, since fixed ([#22853][cc-ime]). A real text field avoids
both kinds.

**Risk to Eddie's rules.** Medium.
- The box takes keyboard focus only when he opens it.
- Using the Mac's own dictation in a text field should need no new permission prompt. That is an estimate, not
  verified.
- A real input method and real dictation cannot be driven headless. They stay under "Not verified"; the team checks
  what it can, and Eddie is not handed a list to try (DEV-TEAM.md, "The team checks, Eddie gives feedback").

**Open:** Q4.

### 5. One yes that covers a scope

**What.** Roadmap item 3, "fewer gates for one decision", was written about the release and update gates in AGENTS.md.
This is its counterpart in the product.

In a task with a lead, a worker's permission prompt or question goes to the lead first. Under a per-task switch Eddie
sets, the lead may then answer it:
- **Deny** with a reason. This is always safe.
- **Approve**, only within what Eddie already said yes to.

Every such answer goes in the task record. Without the switch, nothing changes.

**From.**
- Orca escalates a worker's permission prompt to its coordinator. The coordinator may deny it, and may approve only if
  the user turned on "Let coordinators approve worker permission prompts"; the first answer wins
  ([orchestration][orca-orch]).
- Claude Code's Projects shows the gap from the other side: telling the coordinator to proceed does not answer a
  thread's permission prompt ([projects][cc-projects]).
- Agent of Empires limits what an agent can reach and lets it ask the person to widen that ([MCP][aoe-mcp]).

**Risk to Eddie's rules.** High.
- It is a delegation of permission.
- Answering a native permission prompt needs a hook that waits, which his decision 8 of 2026-12-16 left out ("native
  menus read-only").
- Testing it needs real agents, which spends his subscription and needs his OK.

A first step that adds no new power: the lead may deny, never approve.

**Open:** Q6.

### 6. Triggers with guard rails

**What.** A schedule (cron or a recurrence rule) sends a prompt to an existing conversation, or starts one in a task.
Four guard rails go with it:
1. **A precheck.** An optional command whose failure skips the run, logged as skipped.
2. **One catch-up.** Exactly one catch-up run after the Mac slept through a time.
3. **A run history.** Each run listed, skipped ones with their reason.
4. **Results in the catch-up view.** Runs land in idea 1's unread list.

Events such as a review request or a failing check arrive first as **suggestions** in Waiting. Auto-start is a later,
capped opt-in.

**From.**
- Orca's `--precheck` and `skipped_precheck`, and its missed-run grace ([automations][orca-auto]).
- Claude Code's desktop tasks: "exactly one catch-up run for the most recently missed time", and "hover a skipped
  entry to see why" ([scheduled][cc-sched]).
- Codex's thread automations come back to the same chat ([automations][codex-auto]).
- Agent of Empires' suggested sessions are manual by default, with a capped auto-start, and warn that they act on other
  people's text ([suggested][aoe-suggested]).
- Every local scheduler read runs only while its app is open and the computer is awake ([bots][orca-bots],
  [scheduled][cc-sched], [automations][nim-auto]).

**Builds on.** The daily analysis already runs this way from launchd (DAILY-ANALYSIS.md), with retries and
held-for-inspection delivery. This would make that a general feature.

**Risk to Eddie's rules.** Medium to high.
- It starts agents while he is away, which spends usage.
- Text from issues is untrusted.
- A webhook would need a listening endpoint, which brings credentials and security in.

A local schedule into an existing conversation avoids the webhook and the untrusted text, but not the spending:
every run is a model turn, as each daily analysis is.

**Open:** Q7. He has not yet named a use case.

### 7. Answering from the phone, then push only when he is away

**What.** Two steps, in this order:
1. **Decision queue step 7.** The phone shows Waiting with its buttons and Not now, behind a capability flag. Two
   additions:
   - an "answer the oldest" bar above the reply box;
   - a hold, not a tap, for a destructive answer.
2. **Push, only when step 8 is reopened.** Eddie said "later, not now" on 2026-12-16. When it is reopened, these rules:
   - push only when he is away (not while he types at the Mac, and not while his presence is known). For approvals
     and questions this goes further than Agent of Empires, which still pushes them; it follows Claude Code and
     Nimbalyst;
   - only after a wait has lasted a little;
   - a cool-down per conversation;
   - withdraw the push once answered elsewhere;
   - no content in the payload.

**From.**
- Agent of Empires:
  - a 5-second hold before pushing, and a default 10-second delay for questions and approvals that can be set;
  - typing "suppresses pushes for 30 seconds across every device", but approval and question pushes are exempt once
    their delay has passed; and a 60-second cooldown per session;
  - pushes withdrawn once answered elsewhere, except on iPhone and in Safari, where they stay;
  - an 800 ms hold for destructive approvals, and a bar opening the oldest request ([push][aoe-push],
    [controls][aoe-controls]).
- Nimbalyst: "notifications only go to your phone when you're away from your desktop", and a Lock Screen list ranked by
  how long each session waited ([mobile][nim-mobile]).
- Claude Code: pushes skipped while typing, and a presence file for prompts and questions
  ([remote control][cc-remote]).
- Orca's open bug, in which alerts were silently lost when the push gateway was rate-limited ([#72470][orca-push-bug]),
  is the reliability lesson: a lost push must leave the item on the list.

**Risk to Eddie's rules.** High for push: push keys are credentials, so his word is needed each time, and push
contradicts docs/REMOTE.md ("no push"). Step 7 alone needs a real phone only to confirm by eye.

**Open:** Q8.

### 8. Line comments on a diff, sent back as one message

**What.** A diff view per conversation's worktree, where comments on lines are collected and sent to that agent as one
message. Shifu has no diff view today.

**From.** Seven products converged on it:
- Orca: "a single prompt with all your comments, line-anchored", and unresolved ones go again
  ([annotate][orca-annotate]).
- Agent of Empires ([diff][aoe-diff]).
- Claude Code ([desktop][cc-desktop]).
- Codex ([review][codex-review]).
- Warp ([blog][warp-agents3]).
- Conductor ([review][cond-review]).
- Vibe Kanban ([reviewing][vk-review]).

**Why so low.** Eddie's agents review each other under AGENTS.md rule 2, and much of his use of Shifu is not code. It is
the largest change here and the furthest from his roadmap.

**Risk to Eddie's rules.** Low, but a large new screen.

**Open:** Q9.

### 9. An archive with search, in place of delete

**What.** End and Delete Task archive instead of removing the conversation's record. Search can include the archive,
and an archived record can be restored. Resuming the same native session works only for agents that have a session id:
a plain agent's Resume reruns its command with none (docs/AGENTS.md, "Plain agents").

**From.**
- Orca's session history searches and resumes the transcripts of about 22 agent CLIs ([session history][orca-history]).
- Conductor restores archived workspaces with their chat ([workflow][cond-workflow]).

**Why.** [#414](https://github.com/Nalu-Lab/shifu/issues/414) item 21: End and Delete remove records, search covers only
conversations still in a task, and Delete Task has no undo. It also closes a way to lose data.

**Risk to Eddie's rules.** Low, if the migration of `tasks.json` is tested on a temporary `SHIFU_HOME` and nothing
existing is deleted.

**Open:** Q10.

### Seen and not proposed

| Seen | Where | Why not proposed |
|---|---|---|
| Usage meters with automatic account switching | Orca ([usage][orca-usage]) | It touches credentials; Shifu already shows quotas. |
| Model-written summaries per row | Claude Code ([agent view][cc-agentview]) | They spend usage, and "since you looked" left them out on purpose. Kept as a choice in Q2. |
| Best-of-N runs across models | Cursor ([3.0][cursor-3]); Codex cloud (not verified) | They multiply spending. |
| An agent that fixes CI and never merges | Sculptor ([CI babysitter][sculptor-ci]) | Shifu's dev team does this by process. |
| Rooms shared by several people | Tutti ([README][tutti-readme]) | Shifu serves one person. |

## Open questions for Eddie

Each question is his to answer. The recommendation is the Scout's and is not decided.

1. **Finished turns.** Should finished turns leave Waiting for an "unread" group of their own, so that Waiting holds
   only approvals, questions and stuck conversations? *Recommendation:* yes, with "Mark all read" that never answers
   anything. (Idea 1.)
2. **Outcome line.** On each finished row, use the agent's own closing line with its duration and files changed, which
   is free, or a model-written summary, which spends usage? *Recommendation:* the closing line. (Idea 1.)
3. **Sign-off.** Three parts:
   - Keep accepting in his own terminal (as decided on 2026-12-16), or also add an Accept button behind macOS owner
     authentication?
   - Does the card keep the switch that hides sign-offs from Waiting (off by default), or always show them?
   - Is "Send back" only a message with a "sent back" mark, or a rework state of its own in `shifu sign`?

   *Recommendation:* card and Send back first, as a message only; the card shown only when the switch is on; accept
   stays in his terminal. (Idea 2.)
4. **Compose box.** Opened on a shortcut or always shown? Does ⌘Enter send and Enter make a new line, as in the
   phone's reply box (`app/remote/main.ts`), or the other way round? *Recommendation:* on a shortcut, with the
   phone's keys. (Idea 4.)
5. **Stuck.** Should stuck conversations notify at once, or only be listed? *Recommendation:* one notification for a
   failure, none for an End he chose. (Idea 3.)
6. **Fewer gates.** Is a lead answering its workers' prompts within a scope what "fewer gates for one decision" means
   for the product? If so, may the lead deny only, or also approve when he turns that on? *Recommendation:* deny
   only, first. (Idea 5.)
7. **Triggers.** What is the first job a trigger should start? Is a local schedule into an existing conversation
   enough to begin with, or must a trigger also start new conversations, or listen for webhooks? How many unattended
   runs a day may it spend? *Recommendation:* a local schedule into an existing conversation, with a daily cap on
   runs. (Idea 6.)
8. **Phone push.** It stays "later". Should step 7, answering from the phone, go ahead now? *Recommendation:* yes.
   (Idea 7.)
9. **Diff review.** Does he want to review diffs in Shifu at all? *Recommendation:* not now; ask again after ideas 1–4.
   (Idea 8.)
10. **Archive.** Should End and Delete Task archive by default? *Recommendation:* yes. (Idea 9.)

## How Builders may run things

- Unit tests, Playwright scenes against the mocked backend in `app/tests`, and CLIs only, each through
  `scripts/dev/isolated-test.sh`, with a temporary `SHIFU_HOME` and a private tmux socket. Never the running Shifu,
  its relay or `~/.shifu`.
- These need Eddie's OK through the Lead:
  - anything that opens a window or runs the packaged app;
  - anything that pairs a phone or sends a real push;
  - running real agent TUIs, which spends his subscription;
  - showing a system authentication prompt.

  Ideas 2 (accept), 4 (real input methods and dictation), 5 and 7 have parts that can only be confirmed that way, and
  those parts go under "Not verified".

[orca-activity]: https://orca.dev/docs/activity
[orca-notif]: https://orca.dev/docs/notifications
[orca-chat]: https://orca.dev/docs/agents/native-chat
[orca-mobile]: https://orca.dev/docs/mobile
[orca-orch]: https://orca.dev/docs/cli/orchestration
[orca-annotate]: https://orca.dev/docs/review/annotate-ai-diff
[orca-github]: https://orca.dev/docs/review/github
[orca-install]: https://orca.dev/docs/install
[orca-settings]: https://orca.dev/docs/settings
[orca-files]: https://orca.dev/docs/editing/file-explorer
[orca-1310]: https://github.com/stablyai/orca/releases/tag/v1.4.310
[orca-auto]: https://orca.dev/docs/cli/automations
[orca-bots]: https://orca.dev/docs/bots
[orca-history]: https://orca.dev/docs/agents/session-history
[orca-usage]: https://orca.dev/docs/agents/usage-tracking
[orca-push-bug]: https://github.com/stablyai/orca/issues/72470
[tutti-readme]: https://raw.githubusercontent.com/tutti-os/tutti/HEAD/README.md
[tutti-repo]: https://github.com/tutti-os/tutti
[tutti-mobile]: https://github.com/tutti-os/tutti/tree/HEAD/docs/mobile
[tutti-agents]: https://raw.githubusercontent.com/tutti-os/tutti/HEAD/docs/architecture/workspace-agents-and-automation.md
[tutti-issues]: https://raw.githubusercontent.com/tutti-os/tutti/HEAD/docs/architecture/workspace-issue-manager.md
[tutti-sdk]: https://raw.githubusercontent.com/tutti-os/tutti/HEAD/docs/architecture/claude-code-sdk-runtime.md
[tt-readme]: https://raw.githubusercontent.com/nutthouse/tutti/main/README.md
[aoe-agents]: https://www.agent-of-empires.com/docs/development/adding-agents/
[aoe-push]: https://www.agent-of-empires.com/docs/push-notifications/
[aoe-controls]: https://www.agent-of-empires.com/docs/structured-view/controls/
[aoe-mcp]: https://www.agent-of-empires.com/guides/mcp-control/
[aoe-diff]: https://www.agent-of-empires.com/guides/diff-view/
[aoe-releases]: https://github.com/njbrake/agent-of-empires/releases
[aoe-ime]: https://github.com/njbrake/agent-of-empires/issues?q=is%3Aissue+IME+OR+Chinese+OR+Japanese+OR+CJK+OR+voice
[aoe-suggested]: https://www.agent-of-empires.com/guides/suggested-sessions/
[cond-back]: https://www.conductor.build/announcement
[cond-status]: https://www.conductor.build/changelog/0.35.0-workspace-status
[cond-llms]: https://www.conductor.build/llms-full.txt
[cond-unread]: https://www.conductor.build/changelog/0.25.11-fetch-comments-from-github-mark-workspaces-as-unread
[cond-sounds]: https://www.conductor.build/changelog/0.52.0-sounds-colors
[cond-remote]: https://www.conductor.build/docs/reference/remote-control
[cond-checkpoints]: https://www.conductor.build/docs/reference/checkpoints
[cond-095]: https://www.conductor.build/changelog/0.95.0-agents-that-manage-your-local-workspaces
[cond-review]: https://www.conductor.build/docs/guides/review-and-merge
[cond-checks]: https://www.conductor.build/docs/reference/checks
[cond-first]: https://www.conductor.build/docs/first-workspace
[cond-0106]: https://www.conductor.build/changelog/0.106.0-remote-control
[cond-085]: https://www.conductor.build/changelog/0.85.0-sections-routines-and-a-new-model-picker
[cond-workflow]: https://www.conductor.build/docs/concepts/workflow
[cond-hn]: https://news.ycombinator.com/item?id=50369503
[crystal]: https://github.com/stravu/crystal
[nim-window]: https://nimbalyst.com/docs/session-management/agent-window-and-session-management.md
[nim-prompts]: https://nimbalyst.com/docs/session-management/interactive-prompts.md
[nim-mobile]: https://nimbalyst.com/docs/mobile/mobile-app.md
[nim-teams]: https://nimbalyst.com/docs/developer-features/agent-teams-and-super-loops.md
[nim-worktrees]: https://nimbalyst.com/docs/developer-features/worktrees.md
[nim-quickstart]: https://nimbalyst.com/docs/getting-started/quickstart.md
[nim-releases]: https://nimbalyst.com/docs/getting-started/release-announcements.md
[nim-auto]: https://nimbalyst.com/docs/session-management/automations.md
[codex-notif]: https://learn.chatgpt.com/docs/notifications?surface=app
[codex-anywhere]: https://openai.com/index/work-with-codex-from-anywhere/
[codex-push-req]: https://community.openai.com/t/codex-approval-requests-should-trigger-mobile-push-notifications/1381134
[codex-auto]: https://learn.chatgpt.com/docs/automations?surface=app
[codex-review]: https://learn.chatgpt.com/docs/code-review?surface=app
[codex-import]: https://learn.chatgpt.com/docs/import
[codex-changelog]: https://learn.chatgpt.com/docs/changelog
[cc-agentview]: https://code.claude.com/docs/en/agent-view
[cc-remote]: https://code.claude.com/docs/en/remote-control
[cc-projects]: https://code.claude.com/docs/en/claude-projects
[cc-desktop]: https://code.claude.com/docs/en/desktop
[cc-mobile]: https://code.claude.com/docs/en/mobile
[cc-ime]: https://github.com/anthropics/claude-code/issues/22853
[cc-routines]: https://code.claude.com/docs/en/routines
[cc-sched]: https://code.claude.com/docs/en/desktop-scheduled-tasks
[warp-notif]: https://docs.warp.dev/agent-platform/capabilities/agent-notifications/
[warp-remote]: https://docs.warp.dev/agent-platform/third-party-agents/remote-control/
[warp-manage]: https://docs.warp.dev/platform/managing-cloud-agents/
[warp-multi]: https://docs.warp.dev/guides/agent-workflows/running-multiple-agents-at-once-with-warp/
[warp-agents3]: https://www.warp.dev/blog/agents-3-full-terminal-use-plan-code-review-integration
[warp-voice]: https://docs.warp.dev/guides/agent-workflows/how-to-use-voice-and-images-to-prompt-coding-agents/
[warp-triggers]: https://docs.warp.dev/platform/triggers/
[vk-shutdown]: https://www.vibekanban.com/blog/shutdown
[vk-login]: https://github.com/BloopAI/vibe-kanban/issues/2687
[vk-hn]: https://news.ycombinator.com/item?id=44533004
[vk-review]: https://vibekanban.com/docs/reviewing-code.md
[sculptor-settings]: https://raw.githubusercontent.com/imbue-ai/sculptor/main/docs/help/settings.md
[sculptor-ci]: https://raw.githubusercontent.com/imbue-ai/sculptor/main/docs/help/ci_babysitter.md
[squad-issues]: https://github.com/smtg-ai/claude-squad/issues?q=is%3Aissue+sort%3Areactions-%2B1-desc
[cursor-3]: https://cursor.com/changelog/3-0
[agent-hq]: https://blog.github.com/news-insights/company-news/pick-your-agent-use-claude-and-codex-on-agent-hq/
