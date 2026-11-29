# Shifu as the master's bench

Working goal, 2026-11-29. Eddie reviews each round and may change any of it.

## End point

Shifu is the master's bench for coding agents. The agents are the apprentices, each in its own terminal. Shifu shows the master which one is waiting, lets apprentices hand work to each other, records who signed off what, and keeps every session running when the window closes. It is minimal the way Pi is: if we don't need it, Shifu doesn't build it.

## Focus

- **Minimal core.** The queue of who is waiting, the agents' own terminals, and tell / ask / sign between agents. Everything else (StepFun and Qwen setup, computer use, browser, web pool, remote) is an add-on, outside the main story.
- **No hidden context.** Pi objects to harnesses "injecting stuff behind your back" (mariozechner.at, 2025-11-30). Shifu does inject things, so it shows every one of them and how to remove it.
- **Few promises, each guarded by a test.** A promise goes in the README only once it holds and a test fails when it breaks.
- **Agents working together is the product.** Assign, hand off, review, sign off, all through Shifu, with the master signing last.

## Promises (candidates, to be confirmed by Eddie)

| Promise | Status |
|---|---|
| Sessions outlive the window | Holds; guarded by tests/session_records.rs and tests/resume_status.rs |
| You only look up when one needs you | Needs a status-hook test per agent first |
| Shifu shows everything it adds to your agents | First step: `shifu added` (this round) |
| Nothing leaves your Mac | Not yet: Google sign-in (#148) and the relay make it unclear |

## Checklist

- [x] `shifu added`: own hook files, the person's config files Shifu changed, exact launch commands, and the text put into new conversations, each with how to remove it (round 1)
- [ ] The same list in the app (one page under Settings)
- [x] A stuck message becomes a visible warning within a minute, with the reason (the queue to Codex sat for 15 minutes unnoticed on 2026-11-29): `shifu status` shows it, `--json` carries `queued` (round 2; the app's sidebar still to come)
- [x] `shifu sign`: record a sign-off on a piece of work (who, what was checked, at which commit); the master's sign-off is last; `shifu signs` lists them, `shifu status` shows each task's latest; new conversations are told about it (round 2)
- [ ] Sidebar shows work as assigned / done / in review / signed
- [ ] Handoffs (`tell` / `ask` between agents) shown as one line each under their task
- [ ] Move add-ons out of the main README story; rewrite the opening around the master and apprentices
- [ ] One status-hook test per supported agent, before promising "only look up when one needs you"

## Rounds

- **Round 1 (2026-11-29):** `shifu added`, and this file. Eddie: too small to judge ("just 4 min round").
- **Round 2 (2026-11-29):** stuck-message warnings, `shifu sign` / `shifu signs`, the sign-off line in `shifu status`, and one sentence about signing in the context new conversations get (kept under the 500-character budget).
