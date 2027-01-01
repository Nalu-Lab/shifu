# Decision queue: answer waiting agents in one tap

Eddie asked for this directly on 2026-12-14. The problem, in his words and his `shifu status`: most live
conversations are waiting on him, some for days; several tasks await his sign-off; most of his answers are one word
("yes", "continue", "go ahead"). What he agreed to explore: an agent that needs him asks a structured question with
options, Shifu shows it as buttons answered in one tap on the Mac and on the phone without opening the terminal, "Not
now" snoozes it until a time, and anything older than a day gets a gentle nudge. It must clear the backlog, not add a
second inbox.

This is a plan. Eddie's choices are in [Decided](#decided-eddie-2026-12-16); the steps say
which question they wait on.

## What was measured

One snapshot of the running Shifu, read through its CLI only (`shifu status --json` and `shifu status`, both read-only).
No conversation content was read beyond what `shifu status` prints, and only counts are written here.

```sh
SHIFU_BIN=$HOME/Applications/Shifu.app/Contents/Resources/bin/shifu \
  python3 scripts/design/decision_queue_census.py --json      # 2026-12-15 06:49 UTC, same counts again at 06:52
```

| Figure | Value |
|---|---|
| Conversations in the app | 22 (3 asleep) |
| Waiting on Eddie (`needs_approval` or `needs_reply`) | **15**: Claude 9, Codex 3, Antigravity 3 |
| ...of them `needs_approval` (a permission prompt on screen) | **0** |
| ...`needs_reply` whose detail ends on a question mark (the app's own "asked" rule, `src/agent.rs` `asks_question`; a punctuation match only) | **5** |
| ...`needs_reply` whose detail does not end on a question mark (punctuation only: a finished turn, or a question quoted or phrased without one) | **7** |
| ...`needs_reply` with no detail at all (all Antigravity) | **3** |
| Shape of the 5 questions (estimate: a regex in the script, not a parser) | yes/no 3, names alternatives 1, open 1 |
| Waits older than a day | **10 of 15**; median 1.2 days, oldest 14.1 days |
| Age buckets | under 1 d: 5; 1-3 d: 7; 3-7 d: 1; 7 d or more: 2 |
| Tasks "awaiting master sign-off" (the app's section of the `shifu status` text; all histories read, no ambiguous rows) | **8** (the terminal workbench was not queried: the measuring session had `SHIFU_HOME` set) |

What the snapshot says about where the cost is:

1. **No permission prompts, and the menu share is unknown.** Not one of the 15 waits was a permission prompt.
   AskUserQuestion waits cannot be told apart from finished turns in `shifu status --json`: both are `needs_reply`,
   only `waiting_for` differs, and the status does not say which hook produced it. The question-mark count is no bound
   either: a quoted AskUserQuestion detail such as `请回答“...？”` ends on a closing quote and counts as a finished turn
   (see the fixture in `src/hook.rs`). So how much of the backlog is prose and how much is native menus stays unknown
   until step 1's `wait_kind` is counted; the 12 waits with a detail are where buttons could help, by one path or the
   other.
2. **Perhaps half the waits ask nothing.** 7 waits whose detail has no question mark, plus 3 Antigravity waits with
   no detail. These are punctuation and missing-detail buckets, not proof: a quoted question (`请回答“...？”`) is
   "asked" in the app (`app/src/format.ts` `displayKey`) but lands here, and a wait with no detail may still end on a
   question in its last message. The ones that ask nothing need "seen, carry on" or "done, let it rest", not an
   answer. They count as waiting in `shifu status` even after the app has marked them opened, because the opened mark
   lives in the window's local storage (`app/src/waitingseen.ts`).
3. **Age is the pain.** Two thirds of the waits are over a day old, and nothing reminds: the app notifies once per
   `name|status_since` and never again (`app/src/notify.ts`).

Not measured, and why:

- **How often Eddie answers in one word.** That would mean reading conversation transcripts; the brief allows only
  `shifu status`. It stays his report, not a figure.
- **Codex `request_user_input` questions.** The app reads them from the transcript and attaches them while the
  conversation may still be `running` (`app/src-tauri/src/agents.rs` `PendingQuestions`); `shifu status` does not show
  them, so the census leaves them out. Step 1 adds them, or the plan's coverage excludes them.
- **How many waits over time are AskUserQuestion, permission prompts or Codex `request_user_input`.** One snapshot
  shows 0 approvals; a count over days needs step 1 below (a `wait_kind` in the status), after which the same script
  gives it.
- **Whether a key sent to Claude Code's or Codex's menus picks the intended option.** Checking it needs a real agent
  TUI, which uses Eddie's subscription (spending), so it waits for his OK (see [How to run](#how-the-app-may-be-run)).

## What exists, and what to build on

| Piece | What it does today | Use in the queue |
|---|---|---|
| Status hooks (`src/hook.rs`, `src/launch.rs`, `src/status.rs`) | Claude: PreToolUse/PermissionRequest/Stop and others set `needs_approval` / `needs_reply`, with `waiting_for` (question text, `tool：detail`, or the closing line, 200 chars) and an `approval` key. Codex: PermissionRequest/Stop/Interrupt (no PreToolUse). Antigravity: no permission event, so never `needs_approval`. Kimi, opencode: like Claude. | The source of every queue item. **Option labels of AskUserQuestion are not captured anywhere**; Codex `request_user_input` questions are read by the app from the transcript (`app/src-tauri/src/search.rs`) and are not in `shifu status`. |
| `shifu status --json` (`src/bridge.rs` `Row`) | name, kind, task, status, since, waiting_for, last_message, queued... | Gains `wait_kind` and a wait id (step 1). |
| Inbox, `shifu tell --queue` (`src/inbox.rs` `InboxPump`) | The guarded way text reaches an agent: cancels if the session id or pane changed or past `expires_at`; holds on approval, exit or start; holds while scrolled back or the composer is not empty; re-checks the target and the composer before pressing Enter; confirms receipt from the transcript or the UserPromptSubmit hook. Claude and Codex with a session go through it. | **The delivery path for every button answer.** It lacks one guard: "the wait I answered is still the wait on screen" (step 2). Other kinds (Antigravity included) are pasted directly by `send()` with only the `can_tell` status check. |
| `shifu ask` / `shifu reply` (`src/bridge.rs`, `$SHIFU_HOME/asks/`) | Ids, a question record, first answer wins (hard-linked `.reply`), and a late answer is re-queued into the asker's inbox. Agent to agent only. | **The structured question.** An agent asks the person with options through the same ids and files (step 3). |
| Waiting for you (#422; `app/src/tasks.ts` `waitingList`, `sidebar.ts`, ⌘J) | Approvals, then questions, then finished replies; oldest first; opened approvals and questions stay (since 2026-12-23 not dimmed, and Appearance can hide the questions that were opened), finished replies leave once opened. Age shown per row. | **The queue itself.** Buttons go on these rows; no second list. |
| Answer drawer, Team mode (#412; `app/src/drawer.ts`, `teambar.ts`) | Opens the conversation's real terminal; the person types. No answer command; `pty_write` checks only the PTY id. | Shows the same buttons above the terminal; typing stays the fallback. |
| Notifications (`app/src/notify.ts`, `app/src-tauri/src/notify.rs`) | Mac only, window unfocused, once per `name|status_since`, withdrawn when handled; Dock badge counts the Waiting rows. | The nudge (step 6). |
| Reports back (#366, #393), task record (#359), since you looked (#373) | A worker's closing message goes to whoever told it; the record reads inbox, asks and sign-offs; a per-task "new since you looked" line. | A button answer is an inbox message and a reply in `asks/`, so it shows in the record with no new store. |
| Sign-off (`src/sign.rs`) | Conversations sign; `--master` needs macOS owner authentication and is refused from any Shifu pane ("typed by you in a terminal of your own"). Shown only in `shifu status` text. | Listed in the queue read-only at most; signing from a button contradicts the documented design (question 5). |
| Remote (`app/remote/main.ts`, `remote/src/network.rs`, `server.rs`) | Noise end-to-end encrypted; the phone lists conversations with status every 3 s and sends `paste` (bracketed paste + Enter) or raw `input` keys into a tmux attach. It ignores `waiting_for`; since 0.4.45 it marks and shows an open `shifu ask --you` question as text, answered by typing. No push (docs/REMOTE.md: first version has no push). | A new `answer` operation behind a capability flag, handled by the same backend call as the Mac button (step 7). |

### What can be answered by button safely, per agent

| Wait | Claude Code | Codex | Antigravity | How the answer would reach the agent |
|---|---|---|---|---|
| Finished turn, question in prose (`needs_reply` after Stop) | Yes | Yes | Not through the inbox today: `send()` pastes with only a status check | A new prompt through the inbox, with the wait-id guard of step 2. This is the bulk of the backlog. |
| Structured question asked through Shifu (step 3) | Yes | Yes | After Antigravity goes through the inbox, or with the guard added to `send()` | The answer is a reply to the ask id; the inbox delivers it as a prompt, whatever the agent does by then ([when a question ends](#when-a-question-to-the-person-ends-563)). |
| AskUserQuestion menu | **No, today.** Shifu does not store the options, and no local path presses menu keys. | (Codex `request_user_input`: same) | No such tool | Two possible ways, both open (step 9): a guarded key into the menu, unverified; or a PreToolUse hook answering through `updatedInput.answers`, which only works while the hook is still running, i.e. not hours later, and blocks the terminal while it waits. |
| Permission prompt (`needs_approval`) | **No, today.** Same reasons. A PermissionRequest hook can return allow/deny, but only while it runs (600 s default hook timeout). | Codex approvals: same | No permission event | As above. The phone can already press keys into it (`input`, documented in docs/REMOTE.md), with only an "is it exited" guard: that path is not the one to copy. |
| Awaiting master sign-off | No: needs owner authentication outside Shifu panes by design | | | Question 5. |

The one rule all paths keep: **an answer is delivered only if the wait it answers is still active and still the wait on screen**
(same agent, session id, pane and `wait_id` from step 1, and for a structured question the same ask id). Anything
else is cancelled and the item comes back to the queue, never typed into whatever is there now. One exception, for
structured questions only, is below.

### When a question to the person ends (#563)

A question asked with `shifu ask --you` ends when Eddie answers it, when he writes something in that conversation
himself, when its agent takes it back (`--withdraw`), or when the same conversation asks a newer one, which takes the
older one back. It also ends with its session. Nothing else ends it: a background task that finished, another
conversation's message or a compaction begins a turn, and the question stays. At first any new turn ended it, and 8 of
18 unanswered questions in five days were lost that way.

- **Who asked** is told by the pane the command runs in, as for `--withdraw`, not by its `SHIFU_ID`: the app's home and
  the terminal workbench's can each have a conversation of one name, and an answer goes to the one in the question's
  home. Where no pane says who asked (a script outside every pane, a sandbox that keeps the agent from running `ps`),
  any other turn ends the question, as before.
- **Who began a turn** is told by the prompt hook (`hook::begun_by`): not Eddie when the agent's own program wrote the
  prompt (Claude Code's `source`, or its `<task-notification>`), or when Shifu typed in a message he did not write
  (its queue record). When it cannot be told, it was him.
- **Shown** from the end of the turn that asked, also while the agent works on something else; and asleep, but not once
  the conversation has ended. The conversation then has one row in Waiting for you, and that row is the question: its
  text, its buttons, and its place and age by when it was asked (`ask.at`), read or not. A question five days old says
  so, though its agent finished something a minute ago.
- **Where it is answered:** in its row, above the Answer drawer, and in the open chat itself, under the terminal of the
  tab in front (`app/src/tabask.ts`), from the end of the turn that asked it, read or not. The person who reads the question is in
  the chat, so the buttons are there too. Agents are told to ask only this way and not to repeat the question at the end
  of the reply: the same question twice is answered in words. Answering in one place settles the others, since the first
  answer wins. What is typed in "Other…" under a tab stays there while another tab is in front.
- **Beside the question** the row says in one word that the agent works. When the question was read and a later turn has
  ended since, what that turn ended with is a line below the question's buttons, and the row counts as not read until
  the conversation is opened: with "Hide conversations I've read" on, it comes back for that. Above the buttons that
  line would look like what they answer, as it can be a question of its own. For the same reason a question that has
  left stays above what is left of it, the answer just given (until its wait is over) or text typed for it and not sent.
- **An approval, or the conversation's own menu, comes first.** While one is up the window shows only that, in the row,
  in the drawer and under the tab: a "Yes" beside an approval would be taken for the approval, and a "yes" typed at it
  must not end up in an answer to the question. The question is back, read or not as it was and with the text typed
  for it, once that is answered.
- **The answer** goes to the wait on screen, under the rule above. When there is none, or it is over before the answer
  is in, the answer goes in as an ordinary message, held at an approval, at the menu of the agent's own question tool
  (by its record, whatever the screen shows: a menu takes digits, and the answer's id is full of them) and while the
  input box is in use. It says which question it answers (`Answer to <id>: …`), so it cannot be taken for an answer to
  something else. It is cancelled when Eddie writes there before it is in: the agent would read it after what he wrote
  since. A press, and a draft in "Other…", belong to the question and not to a wait: they outlast turns that begin and
  end.

### A question that only ended a reply

An agent can also ask in the last line of its reply and in no other way. That is a wait like any other, and the next turn
ends it, whoever begins it. When that was not the person, the conversation's own row under its project says the question,
marked as asked earlier, whenever the conversation waits on no approval, no menu of its own and no open `shifu ask --you`
question, until the person writes there, presses the × beside it, or a newer closing question to them takes its place
(`src/earlier.rs`). What waits now has the row; the question is on hover meanwhile. It is a reminder and no wait: the row does not come to Waiting for you for it, no count
or notification goes by it, and it has no answer buttons, as nothing in the terminal waits for that answer any more. Where
it cannot be told who began a turn, it was the person, and the question goes.

Whom a closing question is for goes by what began its turn. Another conversation's `shifu ask` waits for the reply, so the
question is for that conversation. Any other message (a `shifu tell`, a report, work handed over) only tells something and
nobody gets the reply: a lead that reads a report and then asks, asks the person. The exception is a conversation where the
person has never written: a helper that only other conversations talk to has nobody to ask.

## The plan, ranked

Smallest useful first. Each step is one pull request, built and tested headless under `scripts/dev/isolated-test.sh`;
each later step builds on the earlier ones unless it says otherwise. Gains are estimates from the snapshot above,
not measurements of the change.

| # | Change | Gain (estimate unless stated) | What could break | How the Builder proves it | Waits on |
|---|---|---|---|---|---|
| 1 | **Wait identity in the status.** `shifu status --json` rows and the app's agent view carry `wait_kind` (`approval`, `question_tool`, `turn_question`, `turn_done`, `none`) and `wait_id`, a generation the hook increments each time a new prompt appears: on entering a waiting status, and also when one prompt replaces another in place (`hook::apply_event` can swap one approval for a different `PermissionRequest` without leaving `needs_approval`; a repeated event for the same prompt keeps the id). Stored in the agent record and cleared when the wait ends (so an answer typed in the terminal ends it too). Codex `request_user_input` questions, which the app reads from the transcript, get a kind and an id from that source too. Waits that began before the upgrade have no id and may send no event until answered: they stay "Open" only, with no buttons, until their next prompt. `shifu status --json` also carries each task's sign-off state, so the census stops parsing the status text (its parser guesses on titles that imitate a sign-off row). Not a hash of status and `status_since`: that is in whole seconds, so a wait that ends and comes back within one second would repeat the id and let an answer meant for the old wait through. The hook records which event set the wait. Census script reports `wait_kind` counts. | Makes every later step safe and measurable; gives the split between prose questions and native menus that the snapshot cannot. No visible change. | JSON consumers that reject unknown fields (the phone's `Agent` type ignores extras). | Rust: `hook.rs` tests per event and agent set the kind; two waits entered within the same second get different ids; a different approval replacing one in place gets a new id, a duplicate event does not; an agent record written before the upgrade (no id) gets no buttons; `bridge.rs` JSON test. Census test reads the new field. | Nothing |
| 2 | **A guarded one-tap reply on Waiting rows (Mac).** Finished-turn and prose-question rows get a short row of reply buttons and "Open"; a tap queues the text through the inbox with a new `expect_wait` field, and `InboxPump` cancels (item back on the list, unseen) if the agent's `wait_id` is no longer that one. Antigravity and other directly pasted kinds either go through the inbox, or `send()` gets the inbox's own post-paste check (the wait still active and the composer holding exactly the pasted text, just before Enter), or they get no buttons (question 2). A check before the paste alone is not enough: `send()` waits 300 ms between paste and Enter. | Covers the 12 waits with a detail in the snapshot, less those that turn out to be native menus (unknown until step 1), without opening a terminal, if the button texts fit. | Answering the wrong wait if the guard is wrong; a button pressed by accident (one tap is the point). | Rust: inbox test that a queued answer is delivered only while the same wait is active: cancelled when only `wait_id` changes (same session, pane and `status_since`, the same-second case), when the wait ended with no new one (Eddie answered in the terminal, the agent is running), and when the session changes; for a directly pasted kind, a wait that changes between paste and Enter stops the Enter; vitest for which rows get buttons; Playwright scene in `app/tests` (team-bar or a new file added to CI's list) that a tap calls the backend with the wait id. | Q1 (which texts) and Q2 |
| 3 | **Structured questions to the person.** `shifu ask --you [--option TEXT]... QUESTION` (or a separate verb, question 3): records the question with options in `asks/` like any ask, prints the id, does not block, and the agent ends its turn. The status row carries `ask: {id, question, options}`. The SessionStart note (`talk_note`) tells agents to ask closed questions this way. Answer: `shifu reply <id> <option or text>`; first answer wins; delivered through the inbox as `Answer to <id>: <text>` with the step-2 guard. Today `cmd_reply` makes the first-wins `.reply` before queueing, so an answer the guard cancels would leave the question unanswerable: a cancelled delivery must release the reply (or mark it undelivered) so the question can be answered again. The record (`src/record.rs`) shows asks only from inbox messages and answers from `.reply` files, so a `--you` ask needs its own "asked" event, and its delivered answer must not also show as a "told" event: one question, one answer. A conversation that ends its turn on a `--you` ask is a finished turn, which Shifu puts to sleep after the hours set in #361 (`app/src/memory.ts` `toSleep`); either a pending question keeps it awake or the answer wakes it and is then delivered (question 10). Only the person answers a `--you` question: today `cmd_reply` takes the first answer from anyone, so the reply path checks the caller (not from a Shifu conversation, as `sign --master` checks) or `--you` questions get an answer path of their own. | Turns prose questions into real options (3 of the 5 question-mark waits look yes/no, by the script's estimate), for Claude, Codex and Kimi alike, through the existing ask files, record and late-answer path. | Agents asking through Shifu where a terminal menu would have been clearer; notes in `talk_note` cost context tokens in every conversation. | Rust: ask/reply tests for `--you` (record, first answer wins, late answer re-queued, guard on a changed wait, and after a cancelled delivery the question can be answered again; a reply from inside a Shifu conversation to a `--you` question is refused; the record shows one asked and one answered event; an answer to a conversation that went to sleep reaches it by the chosen rule); `shifu record` shows asked and answered. | Q3, Q10 |
| 4 | **Buttons for structured questions** on Waiting rows, above the Answer drawer and under the terminal of the tab in front: one per option, a free-text field and, except under that terminal, "Open". Uses step 3's reply. Only a typed answer is stored, in the page's own storage, from Send until the backend has taken or refused it (`keepWhileSent`, `app/src/keptdrafts.ts`). | One tap for every structured question on the Mac. | Long option labels; many options (cap at the AskUserQuestion limit of 4 plus "Other"). | vitest for rendering and the call; Playwright scene answering from the row and from the drawer; a stale answer comes back to the list. | Step 3 |
| 5 | **"Not now" until a time.** *(Built: `src/snooze.rs`, `app/src/snooze.ts`; times 1 hour, 18:00, 09:00 next day; sign-off rows read-only.)* A snooze per `wait_id` kept in the Shifu home (not local storage, so the phone and the CLI see it); a snoozed item leaves the Waiting list, the badge and `shifu jump` until its time, then returns unseen. `shifu status` shows it as snoozed. A new wait on the same agent ends the snooze. | The list shows only what Eddie can act on now; that matters most for the 10 waits over a day old. | A snoozed item forgotten for good; two snooze stores drifting (local storage vs home). | Rust: snooze record, expiry, cleared by a new wait; vitest: list and badge omit snoozed rows until the fake clock passes; Playwright: "Not now" then time passes. | Q4 (which times) |
| 6 | **A gentle nudge.** *(Built: `app/src/notify.ts` `dailyNudger`, `app/src-tauri/src/nudge.rs`; one summary a day from 09:00 of the waits over a day old, the day kept in `$SHIFU_HOME/nudge-day`, a click to the oldest.)* One notification for waits older than a threshold, per wait at most once per period, or a single daily summary ("4 waits over a day"), with a click to the oldest. Respects snoozes. | Brings back the 10 waits over a day old without a new inbox. | Noise; it changes the tested "once per `name|status_since`" rule in `notify.test.ts`. | `notify.test.ts` with a fake clock: one nudge per period, none for snoozed or answered waits, the existing first notice unchanged. | Q6 (timing, form) |
| 7 | **The queue on the phone.** The phone list shows `waiting_for`, the reply buttons of step 2 and the options of step 4, and "Not now". A new `answer {conversation, wait_id, text \| ask_id, option}` operation (the conversation named, since wait ids count per conversation) behind a capability flag (as `session_create` is) calls the same backend function as the Mac; no keys are sent. | Answers from the phone without opening the terminal, which is where Eddie often is. | Protocol compatibility with older hosts (the capability flag covers it); relay frame size (the list is already split). | `remote/src/network.rs` tests for the operation and the guard, including two conversations waiting with the same wait id; `app/src/remotecontrol.test.ts`. The remote Rust tests are not in CI today: the Builder runs `cargo test --manifest-path remote/Cargo.toml` and says so. | Steps 2-5 |
| 8 | **Push to the phone.** Service worker, a push subscription per paired device, sent by the host or the relay with no content in the payload (to keep end-to-end encryption). iPhone needs the page on the Home Screen, Safari 16.4+, untested today. | Nudges reach Eddie away from the Mac. | Keys for push, a new relay duty, iOS behaviour untested. | Headless: subscription and payload tests; on a real phone only with Eddie. | Q7; touches credentials (push keys), so Eddie's word each time |
| 9 | **Native menus by button** (AskUserQuestion, permission prompts, Codex approvals). First, read-only: store AskUserQuestion options from the hook's `tool_input` and show them with "Open to answer". Answering them waits for a choice between (a) a guarded menu key (same wait id, and the pane's text shows the expected menu at the expected number) and (b) a PreToolUse/PermissionRequest hook that waits a short while for a button answer before the terminal shows the menu. | 0 approvals in today's snapshot; the AskUserQuestion share is unknown until step 1 counts it. | (a) a key landing in the wrong place, the riskiest kind of failure here; (b) the terminal menu hidden while the hook waits (not documented). | (a) and (b) both need a real agent TUI to verify, which needs Eddie's OK (spending); read-only display is tested with hook fixtures. | Q8, and Eddie's OK to run real agents |

Rows that touch documented behaviour, and who decides:

- Step 6 changes the notification rule `notify.test.ts` pins (one notice per wait). Eddie decides the timing (Q6).
- Step 7 adds a second way to answer from the phone beside the documented "press keys" (docs/REMOTE.md); the old
  way stays.
- Step 8 contradicts docs/REMOTE.md ("first version has no push"). Eddie decides (Q7).
- Signing from the queue contradicts `src/sign.rs` (master sign-off is typed by Eddie in his own terminal, refused from
  Shifu panes, owner-authenticated). No step does it; Q5 asks whether sign-off joins the queue at all.

## How the app may be run

- Builders and the census use CLIs, unit tests and headless pages only: `scripts/dev/isolated-test.sh` for every
  test, Playwright scenes against the mocked backend in `app/tests`, never the running Shifu, its relay or `~/.shifu`.
  The census reads the live `shifu status` and nothing else; it writes nothing.
- Anything that opens a window, runs the packaged app, pairs a phone, or starts a real Claude Code or Codex TUI
  (which spends Eddie's subscription) needs Eddie's OK through the Lead. Step 9 (a) and (b) and step 8 on a real
  phone cannot be verified without that.

## Found on the way (not part of this plan)

- `shifu sign help` records a sign-off with the summary "help" instead of printing usage: only `-h` and `--help` are
  treated as help (`src/main.rs`, `src/sign.rs`). Seen happening while writing this plan; the history is append-only
  with no undo. Easy workaround, so P2 by CONTRIBUTING.md section 6; to be filed by the Lead.
- The remote gateway's `remote_keys` sends keys into a pane with only an "is it exited" check (`remote/src/server.rs`).
  From reading code: P3.
- The remote Rust crates' tests are not run in CI (`.github/workflows/checks.yml` runs only the root `cargo test`), and
  docs/REMOTE.md names `remote/tests/acceptance.cjs`, which does not exist. P3.

## Decided (Eddie, 2026-12-16)

Eddie took all ten recommendations as they stood ("take all ten recommendations for the decision queue"):

1. **One tap:** "Yes, go ahead" and "Continue" send at once. "No" and "Stop" open a text box first, so a refusal
   always carries a reason. (Step 2.)
2. **Antigravity and other directly pasted kinds:** no buttons yet; they keep "Open". (Step 2.)
3. **How agents ask:** `shifu ask --you` for every agent, told in the SessionStart note. (Step 3.)
4. **Snooze times:** 1 hour, this evening, tomorrow morning; a new wait on the same agent ends the snooze. (Step 5.)
5. **Sign-off:** listed read-only; signing stays in his own terminal. (Step 5.)
6. **Nudge:** one daily summary at 9:00 of waits over a day old, with a click to the oldest. (Step 6.)
7. **Phone push:** later, not now. Step 8 stays unbuilt until he asks again. (Step 8.)
8. **Native menus:** shown read-only only; Shifu does not answer them by button. (Step 9, first part only.)
9. **"Done, let it rest"** ends the wait for `shifu status` too. *(Built, #542: `src/rest.rs`; an item in the row's
   Not now menu, on `turn_done` waits only.)*
10. **Sleep** still applies to a conversation waiting on a question to him; his answer wakes it and is then
    delivered. (Step 3.)

The questions as they were asked follow, for the record.

## Open questions (as asked)

Each is Eddie's. The steps that wait on one are named.

1. **Which answers may be one tap**, without a second confirmation: "Yes, go ahead", "Continue", "Not now"? Is a
   "No" or "Stop" one tap too? (Step 2.)
2. **Agents outside the inbox** (Antigravity and other kinds that are pasted directly): add the wait guard to their
   path so they get buttons, or leave them without buttons? (Step 2.)
3. **How agents ask:** should agents be told to ask the person closed questions through Shifu (`shifu ask --you`)
   rather than in prose or the terminal menu, and for every agent or only Claude Code at first? (Step 3.)
4. **Snooze times** offered by "Not now" (for example 1 hour, this evening, tomorrow morning), and whether a snooze
   ends when the agent changes state. (Step 5.)
5. **Does sign-off join the queue?** Read-only (listed, signing stays in his own terminal), or not at all. Signing
   from a button would change the master sign-off design. (Step 5, list only.)
6. **The nudge:** after how long (a day?), how often, one per wait or a single daily summary, and at what hour.
   (Step 6.)
7. **Phone push:** wanted at all? It needs push keys (credentials) and a new relay duty. (Step 8.)
8. **Native menus:** should Shifu ever answer AskUserQuestion and permission prompts by button, and if so by a menu
   key or by a hook that waits? Either way it needs his OK to test against real agents. (Step 9.)
9. **"Done, let it rest"** for finished turns that ask nothing (up to 7 + 3 in the snapshot, by punctuation): should it end the wait for
   `shifu status` too (the agent goes idle in Shifu's eyes), or only hide it in the app as today?
10. **Sleep:** may a conversation waiting on a question to him still be put to sleep after the hours he set (#361),
   and woken when he answers, or should a pending question keep it awake (memory)? (Step 3.)
