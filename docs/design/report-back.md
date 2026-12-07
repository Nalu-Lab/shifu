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
  confirmed it first, the hook takes that one, once, marked `hook_claimed`, and only when its submission
  in the transcript comes after where the transcript stood when the last turn ended, kept per session in
  `inbox/<name>/.stopped` at every Stop; a session whose transcript could not be read then is marked unknown, and
  nothing is taken for it). Codex's Interrupt ends a turn too (it reports nothing). A tell still marked Written is
  confirmed as before, but starts a handover only when as many turns of its session had ended when it was delivered
  (`turns_ended`, read under the inbox lock just before Enter) as have now. If it was a `shifu tell`
  from another conversation, `inbox/<name>/.handed` keeps the sender, the sender's start time and the worker's
  session.
- `Stop` that finishes the turn (`turn_done` turning on): the closing message of this Stop (none: a line saying
  there was none, pointing at `shifu read`; CRLF becomes a new line, other control characters go; a longer one than the queue takes keeps its end) goes back, queued like any message (`sent_as: report`), once, to the
  same sender (same start time) from the same worker session.
- Never: a turn the person starts, `shifu ask` (it has `shifu reply`), a report, a sender that cannot take a queued
  message (not Claude/Codex, not there, or a later conversation with its name), a task with reports off, or one
  whose setting cannot be read (tasks.json unreadable, or its switch present but not true/false).
- The task record reads a message's kind and sender from these fields; only older messages are read from their id
  and text.
- The record shows `reported`; the team bar has "Reports back: on/off" per task (`quiet_reports` in tasks.json).
- Start notes: the lead learns results come back by themselves; a helper learns its closing message goes back, so
  it should end with the result instead of a separate `shifu tell`.
