# What Shifu can learn from Pi, Tutti, Orca and others: second round

Eddie asked directly on 2026-12-23: "now u can learn from pi, tutti orca and others". This note adds to
[the first round](learn-from-other-workbenches.md) (2026-12-18) and corrects it. It covers Pi, Tutti in depth, what is
new in Orca, and the three products the first round left as gaps: Herdr, T3 Code, and Superset, which is now called
Paradev.

Ideas only: no code, names, branding or screens are copied. Nothing here is decided; the choices are
[questions for Eddie](#open-questions-for-eddie).

**The short version**
1. Shifu does not listen when a Claude turn fails or is stopped with Esc. Two missing hook events; a small fix.
2. Agents have begun to report their own state to the terminal, in one shared format. Shifu could read Codex's today,
   and the others' once tmux 3.9 is out.
3. Up to six of the 20 conversations waiting on Eddie are finished turns that a lead could take instead. Orca no
   longer alerts the person for those.

## What was measured

On this Mac, read-only, counts only, 2026-12-23 00:21:

```sh
SHIFU_BIN=$HOME/Applications/Shifu.app/Contents/Resources/bin/shifu python3 -I scripts/design/turn_end_census.py --days 14
```

| Waiting on Eddie: 20 (it was 7 on 2026-12-18) | Finished turn | Question |
|---|---|---|
| Alone in its task | 6 | 5 |
| Lead of a task with several conversations | 2 | 1 |
| Not the lead | 6 | 0 |

"Not the lead" follows the app's own rule (`lead_of`, `app/src-tauri/src/taskgoals.rs:316`). It is an upper limit
for "a worker reporting to a lead": some may be conversations Eddie talks to himself.

| How Claude turns ended without a normal Stop (main conversations) | Last 14 days | Last 60 days (`--days 60`) |
|---|---|---|
| Interrupted by the person | 4 | 23 |
| API error | 0 | 4 (2 login, 2 server) |

**tmux and the new status signal**, tested once on a private socket with the bundled tmux 3.8: a program in the pane
printed an OSC 7501 report (explained in idea 2). `pipe-pane` captured it unchanged, so a report can be read. Whether an
agent sends one behind tmux 3.8 differs: Codex does; Pi and Claude Code do not (idea 2 has the sources).

## How the products were read

Four research agents read documentation, source, changelogs, issues and discussions on 2026-12-22 and 23. Links to
source files are fixed to the commit that was read. Nothing was installed, built, run or signed up for. "Not verified"
marks what rests on marketing pages alone. Counts such as 43/18 are reactions/comments for issues and
upvotes/comments for discussions, on those dates.

| Product | What it is now | Overlap with Shifu |
|---|---|---|
| **Pi** 1.11.0 | A coding agent for the terminal that Shifu already launches. **Pi Roam**, its new shared app platform with a coding app in it, runs on the desktop and in a phone's browser and is labelled alpha ([Roam][roam]). | Roam: many sessions and an inbox, but for Pi's own agents (inferred). |
| **Tutti** 0.2.33 | The open-source desktop app has had no release since 2026-09-05. Development seems to have moved to a closed team product of the same name: a pull request there links to a repository that is not public ([#2650][tu-2650]). | High in idea; the open version looks parked. |
| **Orca** 1.4.320 | The broadest workbench, with releases almost daily. | High. |
| **Herdr** | Real terminals on a background server. A newer app and server (`herdr-app`, `herdr-core`) exist beside the older terminal version. | The closest to Shifu's tmux base. |
| **T3 Code** 0.1.18 nightlies | A chat window over agents, driven through SDKs and agent protocols rather than terminals. | Purpose, not terminals. |
| **Paradev** 2.0.23 | Superset under a new name since 2026-10-26 ([post][pa-rename]). One worktree per workspace, built around pull requests. | Partial. |

## Corrections to the first round

| The first note says | Now |
|---|---|
| "tuttui" is Tutti, about two in three | Eddie wrote "tutti" himself on 2026-12-23. |
| Tutti documents no notifications | It has them: a system notification only when its window is not in front ([code][tu-notif]), and an in-app card with answer buttons ([code][tu-card]). |
| Tutti's phone client is in progress | Remote access was switched off for good and its settings removed ([#2384][tu-2384]), in 0.2.27 ([changelog][tu-log]). |
| Tutti's ladder is claimed, auto-checked, accepted | Nothing sets "auto-checked": automated review runs "remain deferred" ([doc][tu-review]). Only "claimed" and "accepted" are real today. |
| Orca's activity inbox is an opt-in experiment | On by default for new users since 1.4.312 ([release][or-312]). |
| "Not now" has no counterpart in the docs read | Orca can snooze its bots' items ([code][or-snooze]), and T3 Code can snooze a thread ([doc][t3-side]). |
| Push only when away: Claude Code and Nimbalyst | Orca's phone default does the same ([code][or-push]). |

## The ideas, ranked

Size: S is one pull request, M two or three, L needs its own plan. "First list" means the nine ideas of the first note.

| # | Idea | Serves | Size | Comes from |
|---|---|---|---|---|
| 1 | Notice when a Claude turn fails or is stopped | Decision queue; first list 3 | S | Claude Code's hooks, Pi, Orca |
| 2 | Read the state agents report themselves | Decision queue; first list 3 | Codex S–M now; the rest M after tmux 3.9 | Pi, Herdr, Orca |
| 3 | A worker's finished turn goes to its lead, its questions still to Eddie | Decision queue, fewer gates | S–M | Orca, Herdr |
| 4 | One yes for a written plan, with named rights and an end | Fewer gates; first list 5 | M | Tutti, Pi Roam |
| 5 | Nobody answers a question that is Eddie's | Fewer gates | S | Orca's mistake |
| 6 | A scheduled run ends as done, failed or nothing to do | Triggers; first list 6 | S on top of triggers | Tutti; Paradev as a counter-example |
| 7 | "Why does it say that?" for a status | Decision queue | S | Herdr |

### 1. Notice when a Claude turn fails or is stopped

**What.** Add two events to the hooks Shifu gives Claude Code: `StopFailure` and `Interrupt`. Keep the reason
`StopFailure` carries (rate limit, login, billing), so the row can say "Login expired" instead of "Finished".

**Why.** `CLAUDE_EVENTS` (`src/launch.rs:53`) has `Stop` but neither of these. Claude's documentation says
`StopFailure` "runs instead of Stop when the turn ends due to an API error", and `Interrupt` runs when Esc ends a turn
(2.1.335 or later) ([hooks][cc-hooks]). Kimi already sends both, so `src/status.rs` and `src/hook.rs` handle them. From
reading, such a Claude conversation keeps showing as running until its next event. **Not seen happen.**

**The same gap in other agents**
- **Codex** sends no hook at all when a turn ends on an API error, by an open user report
  ([#54884][cx-54884], read on 0.163.0). Idea 2 is the way round it.
- **Pi**: Shifu reports a failed turn as an ordinary `Stop` with "Error: …" as its text
  (`integrations/pi/shifu-status.mjs`), and does not listen for `ui_prompt_start`, which Pi has had since 0.84.4 for
  extension dialogs that wait for the user ([events][pi-ext]). Pi's early "finished" and the outdated install command are
  [#553](https://github.com/Nalu-Lab/shifu/issues/553).

**Proof.** Unit tests on the generated settings and on `apply_event`; a mocked scene for the row. What an older Claude
Code does with an event name it does not know has to be checked first. CodeBuddy shares the list.

**Risk to Eddie's rules.** None: no new notification type unless Q1 says so.

### 2. Read the state agents report themselves

**What.** OSC 7501, the Program Status Protocol, is a short sequence a program prints to its terminal: idle, working,
done, blocked or error. Blocked can say why: permission, question or auth ([specification][osc-status]). Shifu would
read it as a **second** source, under its hooks: it fills in where an agent has no hook, never overrules one.

**Who sends it**
- **Codex**, without asking the terminal first ([source][cx-cap]). One user captured its reports with `pipe-pane` inside
  tmux 3.8 ([#65253][cx-65253]).
- **Claude Code** since 2.1.295 ([changelog][cc-changelog]) and **Pi** since 1.1.0 ([changelog][pi-log]). Both ask the
  terminal first and stay silent without an answer ([Pi][pi-status], [Claude Code][tm-5713]).
- **Antigravity**: the installed 1.6.1 contains the sequence; when it sends it was not checked.

**Who reads it.** Orca uses it where hooks are silent; "hooks win" ([README][or-hooks]). Herdr's new server uses only
this and "does not guess from screen text" ([README][he-core]). Its older version was caught out by late hooks
([#198][he-198]), and its documentation says an unknown prompt is taken for idle ([agents][he-agents]).

**In two steps**
- **Now, Codex only.** Its reports can be read with tmux's `pipe-pane`. The cost is one more process per Codex
  conversation that sees all of its output, right after Shifu cut its idle CPU
  ([#524](https://github.com/Nalu-Lab/shifu/issues/524)). Measure that first; if it is not small, wait for step two.
- **When tmux 3.9 is out, every agent that reports.** tmux 3.8, which Shifu bundles (`scripts/build-tmux.sh:10`), drops
  the sequence and does not answer the question. The notes for 3.9 make program name, state and message readable as
  pane formats ([CHANGES][tm-changes]); 3.9 was not released on 2026-12-23. Shifu also prefers a tmux the person
  installed over its own (`tmux_bin_for`, `src/tmux.rs:40`), so it has to work with either.

**What it would add:** Codex turns that fail, expired logins, and a real state for plain agents, which today show as
running while they are open (`docs/AGENTS.md`, "Plain agents").

**What can go wrong.** By open user reports, Codex says working while an asynchronous question waits
([#70197][cx-70197]), and Claude Code sends two "done" reports for one turn ([#115871][cc-115871]). In
[#54884][cx-54884] Codex 0.163.0 reported a failed turn as idle; its current source has an error state, but which release
brought it was not checked.

**Proof.** A fake agent that prints the sequences, in a private tmux of each version; then the real-agent smoke test.

**Risk to Eddie's rules.** Low. Moving to tmux 3.9 must not end conversations running under the older one.

### 3. A worker's finished turn goes to its lead, its questions still to Eddie

**What.** In a task with a lead and reports back on, a worker's finished turn is delivered to the lead and does not
enter "Waiting for you". Approvals and questions still do. If the lead has ended, or does not take the report, the turn
comes to Eddie as today.

**Why.** Up to six of today's 20 waits are of this kind, all in tasks with reports back on. The report already reaches the
sender ([report-back.md](report-back.md)); the row in Waiting is a second copy. Orca made a similar change to its alerts in 1.4.246: a worker's finished turn raises no
banner, push or unread dot ([#36968][or-36968]). Herdr's users ask for a way to mute such workers (22/8), and one warns
that "an unconditional mute would therefore be too broad for my workflow" ([discussion][he-2529]).

**Might be wrong.** Only a turn that began with a lead's `shifu tell` should be left out. A turn Eddie started himself
must stay his, wherever the conversation sits.

**Proof.** `waitingList` unit tests (`app/src/tasks.ts:321`) for each case; then the census above, before and after.

**Risk to Eddie's rules.** Low, but it hides something, so the task's own row should still show it. **Open:** Q2.

### 4. One yes for a written plan, with named rights and an end

**What.** A better shape for first-list idea 5. The lead writes a plan: the tasks, who does each, and what each may do
without asking. Eddie accepts it once, or sends it back with a reason. The yes covers only what is named and ends with
the plan. An agent cannot accept its own plan.

**From**
- Tutti: one plan with an agent, model and permission mode per task; agents "cannot approve their own proposal"
  ([workflows][tu-workflows]).
- Pi Roam's design: an agent asks for admin rights, and the person who approves picks the place and, if they like, an
  end, and can take it back ([target API][pi-roam-api]; some of that document is planned, not shipped).

**A warning from the same place.** Tutti steers every task to full access after that one yes, unless the user asks for
supervision ([workflows][tu-workflows]). The feature is a Lab option
that is off by default ([code][tu-flags]). Shifu should take the plan and leave the full access.

**Might be wrong.** Shifu cannot limit what a CLI does. It can only decide which prompts a lead may answer.

**Risk to Eddie's rules.** Medium: releases, money, credentials and messages under his name must stay outside any plan.
**Open:** Q3.

### 5. Nobody answers a question that is Eddie's

**What.** When an agent or a lead marks a question as Eddie's, it stays open until he answers or it is withdrawn. No
time limit turns it into "decide yourself", and the note an asker gets when its wait runs out says so. Work that does
not depend on it goes on.

**From Orca's mistake.** Workers whose coordinator stopped without answering were told to decide themselves. By one
user's account, a worker "merged its PR before the person had read the question" ([#49273][or-49273], still open). Orca
now holds the question open if the coordinator first replies that it is asking the person ([#68851][or-68851]);
otherwise the worker is still told to decide.

**Where Shifu stands.** `shifu ask --you` has no time limit, which is right. But when `shifu ask` to another conversation
runs out, its note says only that the answer will come by itself (`unanswered_note`, `src/bridge.rs:879`). It does not
say "do not decide this yourself", and nothing links it to a question the lead has passed on to Eddie.

**Proof.** Unit tests on the note; the wording in the start notes.

**Risk to Eddie's rules.** None; it enforces one. The cost is that some work waits while he is away.

### 6. A scheduled run ends as done, failed or nothing to do

**What.** For when triggers are built (first-list idea 6). Every run must say how it ended. "Nothing to do" is kept in
the history and asks for no attention. A run that says nothing counts as failed. Runs missed while the Mac was off are
listed.

**From.** Tutti's separate automation app: no report is an error, and skipped runs are left out of the unreviewed count
([source][tu-auto]). Paradev is the counter-example: it does no "agent-outcome tracking", so a run counts as successful
once its workspace exists ([automations][pa-auto]).

**Might be wrong.** The agent grades itself, so a false "nothing to do" hides a problem.

### 7. "Why does it say that?" for a status

**What.** `shifu status --why <conversation>`: the event that set the status, where it came from (hook, tmux or the
agent's own report), and how old it is.

**From.** Herdr's `agent explain` shows which screen rule decided a state ([agents][he-explain]).

**Why.** Ideas 1 and 2 add sources, and a wrong status then needs one place to look. It also turns "Shifu says running
but it is not" into a bug report with a cause.

**Proof.** CLI tests. No text from the conversation in the output.

## What this round says about the first list

| First list | New evidence |
|---|---|
| **1. Finished work as an unread list** | Be strict about "seen": one Herdr user's finished work was marked seen while they were away, and "mark unread" has 62/18 ([discussion][he-864]). Pi Roam lets the mark only rise, so an old device cannot make something unread again ([decisions][pi-roam-things]). The two rules pull against each other. |
| **3. Stuck** | Resume after a crash only with limits: Paradev resumes only unexpected deaths ([sessions][pa-sessions]); T3 Code's design caps retries and never continues past an approval or question ([doc][t3-updates]). |
| **4. Compose box** | A setting for which key sends is one of Orca's most-wanted requests: 43/18, with recent comments from Chinese and Japanese input-method users ([#21238][or-21238]). That supports ⌘Enter to send (the first note's Q4). Pi returns queued words to the editor when a turn is stopped, so nothing typed is lost ([usage][pi-usage]). |
| **7. Phone push** | Build "is he at the Mac?" before push. T3 Code did not, and the request for it (66/26) says alerts at the desk train people to ignore the ones that matter ([discussion][t3-17335]). |

## Seen and not proposed

| Seen | Where | Why not |
|---|---|---|
| Keep a list's existing rows in place while it is open | Tutti, off by default on the desktop ([spec][tu-activity]) | Waiting's order already depends only on each record (`app/src/tasks.ts:315`). |
| Never resend a message blindly | Herdr ([automation][he-auto]) | Shifu's inbox already checks before Enter and stops when unsure (`src/inbox.rs`). |
| A tip to the agent when its question is hard to read | Orca ([code][or-advice]) | A nice touch, but no evidence that it helps, and its rules fit English best. |
| The user's agent, when asked, sorts workspaces into a stand-up report | Paradev ([skill][pa-standup]) | A model turn each time (inferred); kept as the first note's Q2. |
| Restoring programs after a reboot from their own resume command (OSC 7577) | Pi, Codex request ([specification][osc-resume]) | Shifu already resumes by session id. |

## Open questions for Eddie

The recommendations are the Scout's. The first note's ten questions are still his too.

1. **Failed turns.** When a turn fails on a limit or a login, notify once, or only list it? *Recommendation:* notify
   once, with the reason. Nothing for his own Esc. (Idea 1; the first note's Q5 for this case.)
2. **Workers.** May a worker's finished turn go to its lead only, when the lead handed out the work? *Recommendation:*
   yes, with approvals and questions still coming to him. (Idea 3.)
3. **One yes for a plan.** Is this what "fewer gates" should be: he accepts a written plan once, with the rights named
   in it? *Recommendation:* yes, but first only for prompts a lead may *deny*, as the first note's Q6 says. (Idea 4.)

## How Builders may run things

As in the first note: unit tests, Playwright scenes on the mocked backend, and CLIs, each through
`scripts/dev/isolated-test.sh` with a temporary `SHIFU_HOME` and a private tmux socket. Running real agents to confirm
ideas 1 and 2 needs Eddie's OK through the Lead, except in the release smoke test he already approved.

**Order.** Idea 1 can start now. Idea 7 helps to check idea 2, so build it first. Idea 2 starts with measuring step one. Ideas 3
and 4 wait for Q2 and Q3. Ideas 1 and 3 touch what "Waiting for you" lists, where #546 and #547 are open: after those.

## Not checked

- Antigravity and Kimi sending OSC 7501 in practice; the `auth` kind from any real agent.
- Tutti's new team product and Herdr's phone app beyond their public pages.
- Reddit and Discord (no access), and Rex, the terminal from the protocol's author.

[roam]: https://pi.dev/roam
[pi-ext]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/packages/coding-agent/docs/extensions.md?plain=1#L663-L713
[pi-status]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/packages/coding-agent/docs/terminal-setup.md?plain=1#L250-L262
[pi-log]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/packages/coding-agent/CHANGELOG.md?plain=1#L851
[pi-usage]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/packages/coding-agent/docs/usage.md?plain=1#L40
[pi-roam-api]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/apps/roam/docs/target-api.md?plain=1#L5105
[pi-roam-things]: https://github.com/earendil-works/pi/blob/24110871cb139a4a4cfb77fcec32cc6ceb147708/apps/roam/docs/things-decisions.md?plain=1#L1580
[tu-2650]: https://github.com/tutti-os/tutti/pull/2650
[tu-2384]: https://github.com/tutti-os/tutti/pull/2384
[tu-notif]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/apps/desktop/src/renderer/src/lib/compositeNotificationService.ts
[tu-review]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/docs/architecture/model-access-plans.md?plain=1#L215-L221
[tu-card]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/apps/desktop/src/renderer/src/features/workspace-workbench/services/workspaceAgentDecisionNotification.ts
[tu-log]: https://tutti.sh/changelog
[tu-workflows]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/docs/architecture/workspace-workflows.md?plain=1#L241-L344
[tu-flags]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/apps/desktop/src/shared/featureFlags/catalog.ts#L163
[tu-activity]: https://github.com/tutti-os/tutti/blob/8d117dc617baeee3d8bacff160667d321059cade/docs/specs/2026-08-05-agent-conversation-activity-view-prd.md?plain=1#L85-L108
[tu-auto]: https://github.com/tutti-os/automation/blob/73165dc5516b87f64b211f8a5ea34c76f757703d/server.py
[or-312]: https://github.com/stablyai/orca/releases/tag/v1.4.312
[or-snooze]: https://github.com/stablyai/orca/blob/80be16603ea198dd463d7bde950132f0f2c0c493/src/shared/bots/bot-item-snooze.ts
[or-push]: https://github.com/stablyai/orca/blob/80be16603ea198dd463d7bde950132f0f2c0c493/mobile/src/notifications/delivery-policy/notification-delivery-preferences.ts#L14
[or-hooks]: https://github.com/stablyai/orca/blob/80be16603ea198dd463d7bde950132f0f2c0c493/src/main/agent-hooks/README.md?plain=1#L11-L16
[or-advice]: https://github.com/stablyai/orca/blob/80be16603ea198dd463d7bde950132f0f2c0c493/src/shared/bots/bot-item-ask-advice.ts
[or-36968]: https://github.com/stablyai/orca/pull/36968
[or-49273]: https://github.com/stablyai/orca/issues/49273
[or-68851]: https://github.com/stablyai/orca/pull/68851
[or-21238]: https://github.com/stablyai/orca/issues/21238
[he-core]: https://github.com/herdrdev/herdr-core/blob/b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e/README.md?plain=1#L151-L155
[he-198]: https://github.com/herdrdev/herdr/issues/198
[he-2529]: https://github.com/herdrdev/herdr/discussions/2529
[he-864]: https://github.com/herdrdev/herdr/discussions/864
[he-agents]: https://github.com/herdrdev/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/docs/next/website/src/content/docs/agents.mdx?plain=1#L64-L86
[he-explain]: https://github.com/herdrdev/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/docs/next/website/src/content/docs/agents.mdx?plain=1#L100-L107
[he-auto]: https://github.com/herdrdev/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/docs/next/website/src/content/docs/agent-automation.mdx?plain=1#L72-L82
[t3-side]: https://github.com/pingdotgg/t3code/blob/3f386ce1b67deb3d52e60d3d0c9abbd6d6b9dbce/docs/user/thread-sidebar.md?plain=1#L83-L99
[t3-updates]: https://github.com/pingdotgg/t3code/blob/3f386ce1b67deb3d52e60d3d0c9abbd6d6b9dbce/docs/internals/07_server-updates.md?plain=1#L74-L81
[t3-17335]: https://github.com/pingdotgg/t3code/discussions/17335
[pa-rename]: https://paradev.com/blog/superset-is-now-paradev
[pa-auto]: https://github.com/ParadevAI/Paradev/blob/030cc7a1449c01952ced91cc685036e1a4fbfd4c/apps/docs/content/docs/automations.mdx?plain=1#L122-L173
[pa-sessions]: https://github.com/ParadevAI/Paradev/blob/030cc7a1449c01952ced91cc685036e1a4fbfd4c/apps/docs/content/docs/agent-sessions.mdx?plain=1#L8-L14
[pa-standup]: https://github.com/ParadevAI/Paradev/blob/030cc7a1449c01952ced91cc685036e1a4fbfd4c/plugins/paradev/skills/standup/SKILL.md?plain=1#L12-L62
[osc-status]: https://www.superlogical.com/rex/docs/build/program-status
[osc-resume]: https://www.superlogical.com/rex/docs/build/program-resume
[cc-hooks]: https://code.claude.com/docs/en/hooks
[cc-changelog]: https://github.com/anthropics/claude-code/blob/c0b4966359f4063b7c3fbf190e8fa3aa31c10c60/CHANGELOG.md
[cc-115871]: https://github.com/anthropics/claude-code/issues/115871
[cx-cap]: https://github.com/openai/codex/blob/52baeae2e1fde193e0f879f33ba5c5e39d385686/codex-rs/tui/src/terminal_capabilities.rs#L611-L631
[cx-65253]: https://github.com/openai/codex/issues/65253
[cx-54884]: https://github.com/openai/codex/issues/54884
[cx-70197]: https://github.com/openai/codex/issues/70197
[tm-5713]: https://github.com/tmux/tmux/issues/5713
[tm-changes]: https://github.com/tmux/tmux/blob/f1cad95ed745eb6826e9562526b6800018235dbb/CHANGES
