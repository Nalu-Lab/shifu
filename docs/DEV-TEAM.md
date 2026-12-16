# The dev team

Shifu is built by agents working in parallel, for one person (Eddie) whose attention is the bottleneck. The rules
are in [AGENTS.md](../AGENTS.md) and [CONTRIBUTING.md](../CONTRIBUTING.md). This page says who does what, so that a
new session can take a role without being told the whole history.

There are six roles. One session is the **Lead**, and it is also the Release manager unless Eddie names another
session; the others are agents the Lead starts for one piece of work and that end when it is handed over. Their
briefs are the files in [`.claude/agents/`](../.claude/agents), which Claude Code offers as agent types; any other
agent can be given the same file to read.

| Role | Does | Hands over | Never |
|---|---|---|---|
| **Lead** | Talks to Eddie. Splits his ask into pieces, briefs the others, relays findings between them, and merges what is reviewed and green: the Builders work for it, so it is the author in CONTRIBUTING.md's sense for claiming an issue and for merging. | A short report to Eddie: what is done, what is not verified, and the one question that needs him. | Merges a change it wrote itself without another role's verdict; acts on a guess of what Eddie would say. |
| **Scout** (`shifu-scout`) | Before a large or uncertain change: reads the code, measures, and writes a ranked plan in `docs/design/`. | A plan pull request in which every figure has the command that produced it. | Presents an estimate as a measurement; changes product code. |
| **Builder** (`shifu-builder`) | One change, one pull request, in its own workspace: code, tests, the `changelog.d` note, docs, its own Codex review recorded in the description. | A pull request marked ready, with "Not verified" stated. | Merges; posts a verdict on its own work; edits the main checkout. |
| **Reviewer** (`shifu-reviewer`, or `scripts/dev/review-pr.sh`) | The independent review of the current head commit (CONTRIBUTING.md section 3). Is given the pull request and its diff, not the author's conclusions. | A review posted on the pull request, ending with the verdict line. | Fixes the code; reviews a change it wrote or was briefed on by its author. |
| **Tester** (`shifu-tester`) | Before a release: builds the candidate as the release workflow does (unsigned, never launched), measures it, and hunts for regressions across all the changes since the last release. | A report: findings with P0–P3, which ones should hold the release, and what only a person can confirm on screen. | Fixes anything; launches the app; opens a window. |
| **Release manager** (the Lead, unless Eddie names another session; `shifu-release` prepares for it) | Runs one release under its own claim ([CONTRIBUTING.md](../CONTRIBUTING.md) section 5, [docs/RELEASING.md](RELEASING.md)): has the release pull request and the notes prepared, claims the release, merges it once it is reviewed and green like any other pull request, then tags, publishes and approves its `update-feed` run under AGENTS.md rule 3: by default when the rule's conditions hold, otherwise on Eddie's yes (a separate yes for the update). Says in the claim which of the two it is. Tells Eddie when it is out. | `Released <version>` on the release pull request, once the feed offers it. | Merges a release pull request without its review and checks; tags, publishes or approves while a condition of rule 3 fails, without Eddie's yes; hides a surprise in the build, signing or feed. |

## How a piece of work moves

1. Eddie asks the Lead. The Lead claims an issue, or notes that Eddie asked directly (AGENTS.md rule 1).
2. If nobody knows yet what to change, or the claim is "faster" or "smaller", a Scout measures first and the plan is
   merged like any other pull request.
3. One Builder per change, each in its own workspace (`shifu workspace create`). At most three or four agents run at
   once.
4. The Builder runs `codex review --base origin/main`, records the findings and what it did about each in the
   description, and marks the pull request ready.
5. The Reviewer reads that head commit and posts a verdict. The preferred Reviewer is a model the Builder is not:
   `scripts/dev/review-pr.sh <pr> <worktree>` runs a fresh Codex session. Findings go back to the same Builder; a new
   head needs a new verdict.
6. With `Verdict: ready to merge` on the current head and the four checks green, the Lead merges exactly that commit.
7. Before a release, a Tester checks the candidate while a `shifu-release` agent prepares the pull request for the
   Release manager. The release pull request is reviewed and merged as in steps 5 and 6. When the conditions of
   AGENTS.md rule 3 hold, the Release manager then tags, publishes and, after checking them again, approves the
   update run, and tells Eddie what went out and what the Tester could not verify. When one fails, the Tester's
   report goes to Eddie first; the tag and the update each wait for his yes.

## The standing loop

Eddie confirmed this on December 14, 2026 ("yes to all"), after a day in which he was asked about ten one-word
questions for steps the rules already allowed. The Lead keeps work moving without him, and asks only what is his.

1. **Pick the next piece of work** without asking, in this order: P0 and P1 issues; P2 bugs a user saw; the next step
   of the roadmap Eddie chose (on December 14: the decision queue, then a "while you were away" view, then input
   fixes, then triggers); other P2s. P2 work goes in batches, as CONTRIBUTING.md section 6 says. P3 only when the
   change already touches that code.
2. **Build, review, merge** as in "How a piece of work moves": no question to Eddie.
3. **Release by default** under AGENTS.md rule 3, with everything that rule requires (the release claim, the
   Tester's report without P0 or P1, no open P0 or P1, and the checks again just before approving the update): tag,
   publish and approve the update without asking, then tell him what went out. A release that comes to need his yes
   stays on that path, and its update waits for his separate yes.
4. **Repeat** until nothing is left in step 1 that does not need Eddie. When he has started the Lead with `/loop`,
   it paces itself and carries on between his messages; otherwise it carries on while it has work in hand.

The Lead stops for Eddie only for: a product choice (anything a design lists as an open question, such as what a
feature does or how it looks); rules, money, credentials, and messages sent outside under his name; anything
unexpected in a release, or a P0 or P1 found after one; and something only a person can check on screen when the
next step depends on it.

When it asks, it asks once: the questions wait until the work that does not need him is done or blocked, then go in
one message with a recommendation for each, so that one reply answers them all. Work that does not depend on the answer keeps
going. When a batch ships, the report says what went out, what is not verified, and what needs his eyes on screen.

## What every role keeps to

- **Eddie's screen is his.** No window opens or comes to the front, nothing takes keyboard focus, no app he may be
  using is clicked, typed into, restarted or reinstalled, and no macOS permission prompt appears without him being
  told first. Checks are headless. What can only be seen in the real app goes under "Not verified", and the Lead asks
  Eddie before anything needs his screen.
- **The running Shifu is not a test fixture** (AGENTS.md rule 5). Every test command goes through
  `scripts/dev/isolated-test.sh`, for example `scripts/dev/isolated-test.sh cargo test`.
- **No `git stash`.** The stash is shared by every worktree of a repository; two agents have popped each other's work
  into the wrong one. Set work aside with a commit on your own branch or a patch file.
- **A script or test deletes only what it created**, and never follows a path it was handed into something that
  already existed.
- **Credentials and money wait for Eddie**, each time. A release follows AGENTS.md rule 3: by default when its
  conditions hold, otherwise on his word.
- **English** for notes, pull requests, briefs and reports. The `changelog.d` notes are bilingual, the Chinese line
  first; `docs/UPDATES.md` has its English section on top and the Chinese one under `## 中文`.
- **A report is short and honest**: what changed, what was verified and how, what was not, and any decision the brief
  did not settle. A figure is measured, with its command, or it is called an estimate.

## Running the checks locally

One command runs everything a pull request is checked with, each step through `scripts/dev/isolated-test.sh`:

```sh
scripts/dev/check-all.sh            # add --no-browser to skip the browser tests, --jobs N to change their cap
```

Before anything else, `scripts/dev/check-links.sh` refuses to start if a folder that these tools write in the
repository is a link, or holds a symbolic link or a file with other names:
- `app/node_modules/.vite`, `.vite-temp` and `.vitest-cache`
- `app/dist` and `app/src-tauri/gen`
- `remote/crypto/pkg` and `target/remote-tools`

The runs also keep Vite's and Vitest's caches in the temporary HOME rather than in `app/node_modules`. Plain `npm test` still uses those caches.

Each step also runs with `isolated-test.sh --allowlist`. The tools get only:
- PATH, the locale, TERM, TMPDIR and the user's names;
- the toolchains' homes, `CARGO_TARGET_DIR` and `npm_config_cache`;
- the wrapper's own temporary folders.

No other inherited variable (`DEBUG_FILE`, `PWDEBUG`, `TAURI_*`, `npm_config_*`, ...) reaches them. Without the flag, `isolated-test.sh` passes the caller's other variables on as before.

It runs, and stops at the first failure (`npm ci` runs only where `node_modules` is missing altogether):

1. `scripts/dev/clippy.sh --app`: clippy on the CLI crate and the app's crate, with the Rust release pinned in that
   script (1.100.0). CI runs the same script on the CLI crate in the "CLI (cargo test)" job, so a newer Rust on the
   Mac cannot pass or fail differently from CI. To move to a newer Rust, change the pin and fix what it finds, in one
   pull request.
2. `cargo test --locked`.
3. `scripts/dev/remote-crypto.sh`: builds the remote channel's WASM module (`remote/crypto/pkg`, not committed) when
   it is missing or older than its sources. Without it, the frontend tests that import `app/remote/channel.ts`
   cannot load.
4. `npm test` in `app/`, then its build (`tsc --noEmit` and `vite build`, into a temporary folder rather than
   `app/dist`).
5. CI's Python suites (`tests/test_autopilot.py`, `scripts/release/test_update_manifest.py`,
   `scripts/release/test_relink_docs.py`, `scripts/test_encode_portraits.py`, `scripts/dev/test_dev_scripts.py`,
   `scripts/dev/test_smoke_agent_files.py`; not the real-agent smoke test itself).
6. `scripts/dev/browser-tests.sh`: every real-browser test (`web/test` and the browser files of `app/tests`) against
   a headless Chromium server of its own on a free port, never 9339, where another session's may be listening; the
   web tests at most two files at a time and the app's one at a time, as CI runs them, because Vite servers started
   together in `app/` share a dependency cache and fail to load modules. A failed app browser test is tried once
   more: even one at a time, a Vite server configured differently from the one before rebuilds that cache while its
   page loads, and on a busy Mac the page's import fails. A real failure fails both tries; CI does not retry.

Each script also runs on its own. On a busy Mac lower the cap with `--jobs 1` rather than raising it.

## Which model a role runs on

A subagent may run on Sonnet, and the role decides when (Eddie, December 9, 2026). Each brief's `model:` line is the
default; the Lead names another model in the call when the table says so. When the work does not clearly fit a
Sonnet row, it runs on Opus.

| Role | Model | Why |
|---|---|---|
| **Scout** | Opus | A wrong ranking sends every Builder after it the wrong way. |
| **Builder** | Opus. Sonnet when the brief spells out the exact edit and leaves no design choice: version strings, a config value, a rename, a docs correction. | Most changes meet a choice the brief did not foresee. |
| **Reviewer** | Opus, never lower. The preferred Reviewer is still a fresh Codex session (`scripts/dev/review-pr.sh`). | The verdict is the gate before a merge. |
| **Tester**, package check | Sonnet | It follows a recipe, and its figures come from commands. |
| **Tester**, regression hunt | Opus | It has to notice what nobody asked about. |
| **Release helper** (`shifu-release`) | Sonnet | It follows docs/RELEASING.md and the previous release's diff, and its pull request is reviewed and package-checked afterwards. |
| A lookup for the Lead (where something is, what an issue says, facts to collect) | Sonnet | It is reading, and the Lead draws the conclusion. This is not a role: any read-only agent given a narrow question. |

Work done on Sonnet passes the same review and the same checks as any other. If a Sonnet agent reports that it met a
choice its brief did not settle, the Lead decides it or restarts the piece on Opus; the agent does not guess.

## Briefing an agent

The Lead's brief names the role, the model when it is not the brief's default, the one piece of work, what is
already known or ruled out, the files worth reading, and what to report back. It does not hand a Reviewer or a
Tester the answer the Lead expects: they are given the questions and the diff, and reach their own view.
