# Round 5: reports back (the team closes its own loops)

Belief A, rated highest (4/5): "you shouldn't be the messenger between your agents." Rounds 1–4 gave each task a
lead, a record and glass walls, but work handed out with `shifu tell` still came back only when the person relayed
it or the worker remembered to tell. The lead's start note already promised "reports to you".

## What happens

- `UserPromptSubmit`: the hook confirms which queued message the turn's prompt was (`inbox::acknowledge` now returns
  it). If it was a `shifu tell` (`tell-` id) from another conversation, the sender is kept in
  `inbox/<name>/.handed`; any other prompt clears it.
- `Stop` that finishes the turn (`turn_done` turning on): the sender gets the closing line, queued like any message
  (`report-` id, `from` = the worker), once.
- Never: a turn the person starts, `shifu ask` (it has `shifu reply`), a report (it is not a `tell-`), a sender
  that cannot take a queued message (not Claude/Codex, or not there), a task with reports off.
- The record shows `reported`; the team bar has "Reports back: on/off" per task (`quiet_reports` in tasks.json).
- Start notes: the lead learns results come back by themselves; a helper learns its closing message goes back, so
  it should end with the result instead of a separate `shifu tell`.
