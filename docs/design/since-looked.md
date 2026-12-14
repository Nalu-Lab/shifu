# Round 7: since you looked (catch up on a task)

Direction: "one door, glass walls". Rounds 1–6 gave each task one door (the lead), a record of what its conversations
told, asked, reported and signed, and one window with the others in a drawer. What was still missing is catching up:
after time away nothing said what changed in a task, and the record had to be opened and read from the top, task by
task. Eddie's dilemma was that one entrance feels like losing control of many small things; this round makes the small
things that happened while he was away one glance.

## What changes

1. **A seen mark per task.** The window keeps, in its local storage, when each task was last on screen while the
   window was shown and in front. A task the window has never seen starts at "now", so its history is not news.
   Marks of deleted tasks are dropped.
2. **New in the sidebar.** A task row (the task's line, or its one conversation's row when that stands for it) shows
   how many record events came after its mark. The count is read every 20 s while the window is shown, in one call
   for every task (`task_record_new`); files last written before the earliest of the tasks' marks are not read at all, and a task does not count files written before its own mark. That call reads
   the inbox and the answers once for all the tasks, from the earliest of their marks, and then counts each task from
   its own mark (#425): nothing is kept between calls, so a file that arrived, changed or went is seen by the next
   one. A new count does not start while the last one is still under way (the marks still move); the next 20 s tick
   counts again.
3. **Since you looked.** Opening a task with news, or coming back to the window with a task on screen, shows a line
   under the team bar: how many are new, the newest three with send-backs, reports and sign-offs first, a Record
   button (with how many more) and ×. It goes when closed or when another task opens; the task then counts as seen.
   The line is read with `task_record_unread`, which counts every unread event (not the record popover's last 200)
   and picks the three to name. A task's mark moves only once that read succeeded: a look still waiting for it, or
   one that failed, leaves the news for the next look, and looks that overlap share the first one's mark.
   Sign-off histories last written before a mark are not read for the counts, and a task whose record cannot be
   read is left out of them instead of failing the rest.

## Not in this round

- Summaries written by a model; the line is the record itself.
- Marks per conversation, or kept across Macs (they live in the window).
- Events that are not in the record (a conversation finishing a turn on its own, failing to start).

## Checks

- Rust: counts per task from each task's own mark; a task not asked, or no longer listed, is left out; old files are
  not read, while the whole record still is. One count of eight tasks reads each inbox file newer than the earliest
  mark exactly once, gives each task the count its own record gives, and sees a file that arrives, changes or goes.
- Unit: ordering and filtering, reading marks back, dropping marks of deleted tasks; a count asked for while the last
  one is under way does not start (a new task still gets its mark), the one under way still shows its answer, and one
  that failed lets the next start.
- Browser (real main.ts, small backend): a count on another task and none on the one on screen; opening it shows the
  line in the right order, the Record button opens the record, × marks it seen and it does not come back; a first
  look flags nothing; a task of one conversation shows its count on its row; leaving the window and coming back
  shows what came meanwhile, and switching task closes the line.
