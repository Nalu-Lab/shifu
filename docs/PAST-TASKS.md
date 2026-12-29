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

## Eligibility and conflicts

A finished turn is not task acceptance. The read-only preflight checks each member's original session identity, finished-turn marker, pending work, approvals, unanswered questions, unsent terminal input, undelivered messages, retained child programs, listeners and live computer-use approvals. A live member must have a positively empty input box and verified process/pane ownership. Unknown or failed probes keep the task in the Task List and identify the member and blocking reason. Confirmed asleep members can pass without starting them. Existing member sign-off records remain records; awaiting the owner's sign-off or requested changes block moving the task.

Window drafts also block the move. If an event overtakes the check, the move is rejected. New messages, approvals, member/session changes or local drafts restore the original row without starting a conversation. Existing task, agent, sign-off and input events drive reconciliation. InboxPump also publishes a pending-state change from the history it already scans, before the sidebar's minute-old held-message hint; it keeps one fingerprint per current member, including delivery-unconfirmed phases, and retains no message body or prior receipt ID list. This feature adds no resident scanner or polling timer. On restart, saved preferences are shown only after a fresh matching preflight. Damaged, missing, unreadable or conflicting preferences show the original tasks. A changed Mac/home/socket fails the fingerprint check. Names do not establish identity.

The `shifu.past-tasks.v1` local preference stores one entry per task: task identity/member state and a fingerprint of local records. It stores no transcript, message body, draft text, deliverable copy, layout copy or second task. A backend state change removes the preference rather than guessing which state should win. The Show All Tasks control disables the display rule in the current window; the original list immediately reappears. Moving a task again reenables the display rule.

### Checking questions in a saved Codex conversation

Past Tasks looks for one local transcript per Codex member under the configured sessions folder. A file ending in `-<session-id>.jsonl.zst` can be the only copy even when the Codex index still names `.jsonl`. Shifu reads either format directly, checks the opening session ID and follows questions, receipts and explicit answers to the end. An accepted asynchronous question still needs an answer. A lookup does not start a conversation, write a plain copy or change the index. Search, closing a conversation and delivering a reply keep their existing paths.

Two matching files, a link in place of a local transcript, conflicting session or tool call IDs, unreadable events and incomplete compressed streams keep the task in the Task List. On macOS the check stops before reading an offloaded transcript or listing an offloaded session directory. Shifu checks for replacements, edits and new competing files before accepting a move. The lookup uses the existing search bounds of eight subdirectories and 200,000 entries. Each history is limited to 256 MiB on disk and after decoding, 16 MiB per line and an 8 MiB Zstandard window. Reaching a limit without verifying the entire history keeps the task visible.

## Read and resume paths

Expanding a Past Task reads existing task collaboration records. It does not use the ordinary task-opening path, start the lead or mark unread work read. Existing reported/told/sign-off text and absolute local Markdown file links are displayed. Missing handoff records, absent deliverable links and failed file opens are reported; Show in Finder locates the original project without generating substitutes. File contents and paths are not guessed from another same-name task. The existing task-record API only exposes a shortened first line; links outside that bounded summary are currently unrecognized, and the view offers Show in Finder. No generic event payload or cache is expanded to retain original message bodies. The native deliverable gate resolves symlinks immediately before opening; runnable files, application bundles, directories and unrecognized types go to Finder instead of being launched.

Resume Original Conversation is hidden by default for every environment. The explicit local per-kind opt-in `shifu.original-resume.opt-in-kinds.v1` must contain the requested kind (for example `["codex"]` in the isolated fixture). This is an opt-in for validation, not evidence that an environment has passed Stage 2A. Corrupt or missing opt-in state offers no entry. The backend must still reject unsupported or unverified environments.

Resume Original Conversation calls `agent_resume_original` with `{ taskId, name, sessionId, cwd, kind }`. The task is returned to the list before calling it. A rejected command opens no member and has no ordinary name-only fallback. On success, the frontend refreshes the agents, rechecks ownership and identity, then focuses that member through a path that suppresses the ordinary `resumeExited` hook and drawer opening hook. Opening an already running exact member reuses it. The Stage 2A backend remains responsible for current ownership, original-session readiness, single launch-attempt handling and supported environment gates. This Stage 2B branch cannot be integrated before that contract is present and independently verified.

## Verification boundary

Local tests use private synthetic tasks, five visible members and fixture-only IPC. Child sessions remain session-storage accounting objects rather than additional sidebar members. The list controller performs five repeated move/read/return cycles and a seeded 1,000-step walk, checking that task/member identities and active work never change. Native preflight fixtures cover unresolved delivery phases, damaged records, sign-off state and local identity conflicts. Offscreen WebKit checks exercise the actual Sidebar/PastTaskView against mock IPC; they do not invoke a real agent, file opener or user session. Successful fixture checks do not establish real Codex/Claude original-session readiness; Stage 2A acceptance and the integrated candidate must verify that separately.


Known conservative limits: question-file changes in another task can currently restore an unrelated historical row, and unresolved receipts from an earlier same-name member can block moving a replacement task. Both fail toward keeping work visible. History preflights are event-driven and execute one at a time; superseded queued checks are discarded before probing. Unrelated events may still trigger a fresh check of an unchanged historical task. These are non-blocking follow-ups from the required self-review; no task data is removed. Encoded-space link destinations that cannot be resolved exactly remain unsupported. Multiline links outside the existing shortened record are intentionally not reconstructed.
