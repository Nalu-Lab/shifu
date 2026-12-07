# Round 4: glass walls (see into a task without opening its tabs)

Direction: "one door, glass walls" (2026-12-06). Rounds 1–3 gave each task one door (the lead, folded rows), a record,
and sleep for idle conversations. What is still missing is the glass: with the task open, the only way to see what
another of its conversations is doing is to open its tab, so tabs pile up again.

## Pieces

1. **Team bar.** When the task on screen has two or more conversations, a thin bar sits at the top of the
   conversation area: one chip per conversation, the lead first (tagged Lead), then the sidebar's order. Each chip
   has the status dot and the name the sidebar uses. A chip that needs you stands out; a chip whose tab is on screen
   is marked. Clicking a chip brings its tab to the front, opening it if needed. A task of one conversation has no bar.
2. **Peek.** Hovering a chip (or focusing it with the keyboard) opens a read-only panel with the last lines that
   conversation shows, its state line above them, and an Open button. It refreshes while open and the window is
   shown, and stops otherwise. Backend: `agent_peek(name, lines)` captures the pane's last lines, the way `shifu read`
   does. A conversation with no pane shows its last message instead.
3. **Only the lead.** A button at the end of the bar closes this task's other tabs. Their conversations keep running
   and stay one click away in the bar. Closed tabs go into the usual reopen history.

## Not in this round

- Changing which tabs a task opens with, or opening tabs automatically. The person decides what stays open.
- Peek for tasks other than the one on screen.

## Checks

- Unit: the bar's model (order, lead, needs-you, on-screen), and the screen-tail function.
- Browser (real main.ts, small backend): the bar appears only for 2+ conversations, a chip click opens its tab, peek
  shows the captured lines and refreshes, Only the lead closes the others and keeps the lead.
