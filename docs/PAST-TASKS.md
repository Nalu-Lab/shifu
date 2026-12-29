# Past Tasks

Past Tasks changes only this Mac's task-list display. It keeps the same task ID, project, member identities, ordering, pins, saved tab layout, unread state, sign-off history and files. It does not approve a deliverable, archive a Codex session, sleep a process, compress a transcript or delete anything.

| Chinese | English | Action |
| --- | --- | --- |
| 历史任务 | Past Tasks | Expand existing task records, deliverable links and the original member list under the original project. |
| 移入历史任务 | Move to Past Tasks | Store a local display preference after a read-only eligibility check. |
| 移回任务列表 | Return to Task List | Remove that display preference. |
| 打开成果文件 | Open Deliverable | Open an existing local file link without starting any conversation. |
| 接回原对话 | Resume Original Conversation | Return the task to the list, confirm its exact original member through the dedicated backend command, then open only that member. |
| 原会话就绪 | Original session ready | The current instance has proved it loaded the specified original session; a terminal window or old text alone is insufficient. |
| 送达未确认 | Delivery unconfirmed | Delivering, Written and Unknown remain separate stored phases; none is permission to resend. |

**The rule.** A task in Past Tasks stays there until something in that task needs the person or changes who is in it; nothing that happens in another task, and no change of an agent's state that asks nothing (falling asleep, waking by itself, a lost pane after a Mac restart), brings it back.

## Eligibility and conflicts

A finished turn is not task acceptance. The read-only preflight checks each member's original session identity, finished-turn marker, pending work, approvals, unanswered questions, unsent terminal input, undelivered messages, retained child programs, listeners and live computer-use approvals. A live member must have a positively empty input box and verified process/pane ownership. Unknown or failed probes keep the task in the Task List and identify the member and blocking reason. A member that has ended passes without being started when nothing was unfinished in it: asleep, or ended with no sleep, as after a Mac restart. For the latter the record counts the turns that began and notes the last one that finished (`WaitRecord::begun` and `done`), because the end itself clears the finished-turn mark; a turn cut off by the restart, a last reply that asked something and unread messages still keep the task in the list. Existing member sign-off records remain records; awaiting the owner's sign-off or requested changes block moving the task.

Window drafts also block the move. If an event overtakes the check, the move is rejected.

## What brings a task back

The native check (`src/app_session/past.rs`) gives a task a **mark**, a fingerprint of who is in it and what has come to it: each member's name, kind, folder, creation and original session; the turns that began there, its waits and the prompts the person wrote; its messages by their ids; and the questions a member asked or was asked, with whether they were answered or withdrawn. The mark is saved with the choice. Other tasks' questions, messages and records are not in it. Neither is anything that sleeping, waking, a lost pane or a restart rewrites (status, pane, revision, a message's receipt), nor the Mac's network name, the task's name, mode and order.

A look at a task in Past Tasks has one of three outcomes:

- **It stays.** The mark is the one it was moved with and nothing in it waits for the person. Nothing has begun in it since it was found finished and at rest, so it does not have to be confirmed at rest again: a redrawn terminal, a slow tmux or an unreadable transcript is no reason to bring it back.
- **It returns, and the choice is removed.** The mark differs (a new turn, message, question, answer, session or member), or something waits there: a running turn, an approval, a question, an unread message, a reminder, an observation, a computer-use approval, a sign-off.
- **It shows, and the choice is kept.** Something about this task cannot be told now: a member's record, an inbox, a question file, the sign-offs or the task list cannot be read, or its input box holds text typed past Shifu's window. The next look that can tell decides. A question file that cannot be read may belong to any task, so it shows them all.

A draft in one of Shifu's own fields, or anything typed into a member's terminal, returns that member's task at once without a look. Typing never causes a look at any task.

Each task is looked at once when the window opens, and is shown until that look is done. After that only its own events cause a look, one per task however many arrive together: a change in what the window knows of its members, or an event that names it. `pasttasks-state-changed` names the conversations whose inbox changed, from the history InboxPump already scans, before the sidebar's minute-old held-message hint (one fingerprint per current member, including delivery-unconfirmed phases; no message body or prior receipt ID list is kept). It also names the conversations a question was asked by or of when one is asked, answered or withdrawn, since an answer can come to a conversation that has ended and takes no message: the app's existing half-second look at the records also stamps the `asks/` folder, and lists it only when that stamp moved. `signoffs-changed` names the tasks, and `computer` carries the requests that wait. A hidden task stays hidden while it is looked at. There is no resident scanner or polling timer.

Damaged or missing preferences show the original tasks. A changed home or socket gives another mark. Names do not establish identity.

The `shifu.past-tasks.v1` local preference stores one entry per task: its ID and its mark. It stores no transcript, message body, draft text, deliverable copy, layout copy or second task. The Show All Tasks control disables the display rule in the current window; the original list immediately reappears. Moving a task again reenables the display rule.

## Read and resume paths

Expanding a Past Task reads existing task collaboration records. It does not use the ordinary task-opening path, start the lead or mark unread work read. Existing reported/told/sign-off text and absolute local Markdown file links are displayed. Missing handoff records, absent deliverable links and failed file opens are reported; Show in Finder locates the original project without generating substitutes. File contents and paths are not guessed from another same-name task. The existing task-record API only exposes a shortened first line; links outside that bounded summary are currently unrecognized, and the view offers Show in Finder. No generic event payload or cache is expanded to retain original message bodies. The native deliverable gate resolves symlinks immediately before opening; runnable files, application bundles, directories and unrecognized types go to Finder instead of being launched.

Resume Original Conversation is hidden by default for every environment. The explicit local per-kind opt-in `shifu.original-resume.opt-in-kinds.v1` must contain the requested kind (for example `["codex"]` in the isolated fixture). This is an opt-in for validation, not evidence that an environment has passed Stage 2A. Corrupt or missing opt-in state offers no entry. The backend must still reject unsupported or unverified environments.

Resume Original Conversation calls `agent_resume_original` with `{ taskId, name, sessionId, cwd, kind }`. The task is returned to the list before calling it. A rejected command opens no member and has no ordinary name-only fallback. On success, the frontend refreshes the agents, rechecks ownership and identity, then focuses that member through a path that suppresses the ordinary `resumeExited` hook and drawer opening hook. Opening an already running exact member reuses it. The Stage 2A backend remains responsible for current ownership, original-session readiness, single launch-attempt handling and supported environment gates. This Stage 2B branch cannot be integrated before that contract is present and independently verified.

## Verification boundary

Local tests use private synthetic tasks, five visible members and fixture-only IPC. Child sessions remain session-storage accounting objects rather than additional sidebar members. The list controller performs five repeated move/read/return cycles. The rule above is checked in both directions after every step of two seeded random walks: 9,600 steps over real records and the real hook code (sleeps, wakes, restarts, lost panes, questions and answers in this and other tasks, messages, approvals, drafts, damage, members coming and going), and 12,000 steps over the list controller (the same events, typing, windows opened again, damaged and unwritable preferences). `tests/memory.rs` puts a real process to sleep and loses a real, private tmux server under a past task. Native fixtures cover unresolved delivery phases, damaged records, sign-off state and local identity conflicts. A scene over the app's own page counts looks with 100 past tasks: none for 60 keys in a terminal, none for another task's change, one for a member's. Offscreen WebKit checks exercise the actual Sidebar/PastTaskView against mock IPC; they do not invoke a real agent, file opener or user session. Successful fixture checks do not establish real Codex/Claude original-session readiness; Stage 2A acceptance and the integrated candidate must verify that separately.

Known limits: unresolved receipts from an earlier same-name member can block moving a replacement task, and a question file that cannot be read shows every past task until it can be; both fail toward keeping work visible. Text typed into a member's box past Shifu's window (another terminal attached to its tmux) is seen only at the next look at that task, and only in a Claude or Codex box drawn between its two rules. Encoded-space link destinations that cannot be resolved exactly remain unsupported. Multiline links outside the existing shortened record are intentionally not reconstructed.
