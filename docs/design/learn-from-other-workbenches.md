# What Shifu can learn from other multi-agent workbenches

Eddie asked directly on 2026-12-18 for an agent that "aims to learn from Orca, tuttui or other platforms". This note
is the Scout's answer: what other workbenches for several coding agents do that Shifu does not, or does better, in the
areas Eddie cares about, and at most ten ranked ideas. It is ideas only: no code, names, branding or screens are taken
from any product, and every product choice is left as an open question for Eddie.

Draft: the research is still being written up.

## What was measured

One read-only snapshot of the running Shifu, counts only, with the decision queue's census script:

```sh
SHIFU_BIN=/Users/rico/Applications/Shifu.app/Contents/Resources/bin/shifu \
  python3 -I scripts/design/decision_queue_census.py --json        # 2026-12-18 08:32 UTC
```

| Figure | 2026-12-15 ([decision-queue.md](decision-queue.md)) | 2026-12-18 |
|---|---|---|
| Conversations | 22 | 21 |
| Waiting on Eddie | 15 | 7 |
| ...of them finished turns that ask nothing (`wait_kind: turn_done`) | not measurable then | 7 of 7 |
| Waits over a day old | 10 | 1 (oldest 1.1 days) |
| Tasks awaiting his master sign-off | 8 | 10 |
