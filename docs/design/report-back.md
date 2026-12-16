# Round 5: reports back (the team closes its own loops)

Belief A, rated highest (4/5): "you shouldn't be the messenger between your agents." Rounds 1–4 gave each task a
lead, a record and glass walls, but work handed out with `shifu tell` still came back only when the person relayed
it or the worker remembered to tell. The lead's start note already promised "reports to you".

## What happens

- Every queued message from another conversation carries its kind apart from its id (`sent_as`: `tell`, `ask`,
  `report`), so a caller's own `--id` changes nothing, and a tell keeps its sender's start time from the moment it
  was queued.
- `UserPromptSubmit`: the last turn's handover is forgotten first, before anything that can fail. Then the hook
  confirms which queued message the turn's prompt was (`inbox::acknowledge` returns it; when the transcript scan
  confirmed it first, the hook takes that one, once, marked `hook_claimed`). It starts a handover only when it was
  delivered in this same turn: every Stop, StopFailure and Codex Interrupt counts an ended turn per session in
  `inbox/<name>/.stopped`, delivery keeps that count (`turns_ended`, read under the inbox lock just before Enter),
  and the two must still match. If it was a `shifu tell` from another conversation, `inbox/<name>/.handed` keeps
  the sender, the sender's start time and the worker's session.
- `Stop` that finishes the turn (`turn_done` turning on): the closing message of this Stop (none: a line saying
  there was none, pointing at `shifu read`; CRLF becomes a new line, other control characters go; a longer one than the queue takes keeps its end) goes back, queued like any message (`sent_as: report`), once, to the
  same sender (same start time) from the same worker session.
- Never: a turn the person starts, `shifu ask` (it has `shifu reply`), a report, a sender that cannot take a queued
  message (not Claude/Codex, not there, or a later conversation with its name), a task with reports off, or one
  whose setting cannot be read (tasks.json unreadable, or its switch present but not true/false).
- The task record reads a message's kind and sender from these fields; only older messages are read from their id
  and text.
- The record shows `reported`; the team bar has "Reports back: on/off" per task (`quiet_reports` in tasks.json).
- Off for a new task (#393): every place that makes a task (the app, `shifu task create`, a conversation in no
  task) stores `quiet_reports: true` (`taskfile::NEW_TASK_QUIET`); `shifu new --task` places a conversation in a
  task that exists, whose setting it keeps, and the person turns reports on from the team
  bar, which stores nothing (the field is written only when true). A task made before that stores no field and
  keeps reporting, as it did; no migration rewrites it.
- Start notes follow the switch: with reports on, the lead learns results come back by themselves and a helper
  learns its closing message goes back, so it should end with the result instead of a separate `shifu tell`; with
  reports off, the lead is told to check with `shifu read` and a helper to send its result with `shifu tell`.
- A conversation that joins a task is announced to the lead (#355) only while the task's reports are on. The note
  is typed into the lead as a prompt and starts a turn; with reports off that turn handed the newcomer work nobody
  asked for (#393). The team bar shows the newcomer either way.
- Delivered in the background (#393): a report, like any queued message, goes in through tmux and moves nothing on
  screen. The one place that did was the drawer opened with "Answer", which closed itself once its conversation went
  back to work, also when what sent it back was a delivered message and not the person: the view went back to the
  lead and took the keyboard. It now closes by itself only after the person answered from the drawer what it last
  asked (its `wait_id`, or for an older record its status and `status_since`): a question asked in text by a message
  sent with Enter, an approval by a key or click that is no mere navigation. Typing a draft and erasing it, the
  arrows, "Back to latest" and what the terminal answers by itself are not answers, and whether the person
  answered is decided once, when it stops asking. A button answer to that same wait counts too: an option or
  "Other" of a `shifu ask --you` question above the drawer, or a one-tap reply in Waiting for you
  (`app/src/answered.ts`); one refused, cancelled or never sent is taken back. A key counts once it was written to
  the program. When the question goes away under someone typing in "Other" (the conversation went to work on a
  delivered message), the field keeps its text and the keyboard and sends nothing, for that conversation only (the
  drawer showing another one, or closing, clears it); another question in its place still takes the field back. A
  button answer is looked at again until the drawer closes, so one cancelled meanwhile closes nothing.
