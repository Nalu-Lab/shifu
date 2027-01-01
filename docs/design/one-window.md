# Round 6: one window per task (you talk to the lead)

Eddie, 2026-12-07: "if the new version is still one task with many windows, it's no different from now." Rounds 1–4
made the many tabs easier to read; round 5 made results flow back to the lead. This round removes the tabs: a task
is one window, the lead's, and the others run behind it.

## What changes

1. **A task opens on its lead only.** A task with no saved layout opens the lead's tab, not one per conversation.
   Its other conversations get no tab of their own unless the person asks for one. The person's own saved layouts
   are kept as they are; "Only the lead" clears an old one in one click.
2. **The others open in a drawer, over the lead.** Clicking another conversation of a task of several (its chip,
   its sidebar row, a "Waiting for you" item, a notification) opens it in a drawer on the right of the lead's
   window: its live terminal, the real one, so an approval or a question is answered in the agent's own screen.
   The drawer has "Open as tab" and "Close". One at a time; switching task closes it. A conversation that already
   has a tab still opens in its tab.
3. **What needs you comes to the lead's window.** When another conversation of the task on screen needs you (an
   approval or a question), a line under the team bar says who and what, with "Answer". Answer opens the drawer;
   once you answered it there and it went back to work, the drawer closes by itself, unless text you typed and did not
   send is still in Other… (#393: a message Shifu delivers to it, such as a report, is no answer and closes nothing; see
   report-back.md). Opening a task lands on the lead, and the line shows what waits, instead of jumping to the
   conversation that needs you.
   A conversation whose tab is on screen needs no such line: what it asks with `shifu ask --you` has its buttons under its
   own terminal (`app/src/tabask.ts`), while no drawer lies over it.

## Not in this round

- Typing an approval into another conversation without showing its screen: each agent draws its approval
  differently, and a wrong key could approve the wrong thing.
- Changing saved layouts the person already has.

## Checks

- Browser (real main.ts, small backend): a task with no saved layout opens one tab; a chip and a sidebar row open
  the drawer (no new tab), "Open as tab" moves it to a tab, a conversation with a tab opens there; the needs-you
  line appears and Answer opens the drawer, which closes once answered from it and back at work; switching task closes it.
