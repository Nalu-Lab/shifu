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
   once. **One role, one job, then the agent ends** (Eddie, December 23, 2026): the next job gets a fresh agent with a
   brief of its own, not an old one woken up with its whole conversation.
4. The Builder runs `codex review --base origin/main` once, while its full suites run, records the findings and
   what it did about each in the description, and marks the pull request ready.
5. The Reviewer reads that head commit and posts a verdict. The preferred Reviewer is a model the Builder is not:
   `scripts/dev/review-pr.sh <pr> <worktree>` runs a fresh Codex session. Its findings are a new job: a fresh Builder
   takes them, briefed with the review, the pull request and its workspace, or the Lead when they come to a few lines.
   A new head needs a new verdict.
6. With `Verdict: ready to merge` on the current head and every check green, the Lead merges exactly that commit.
   First the Lead looks at `main`'s last finished `checks` run: its macOS job runs only after a merge, so a failure
   there shows nowhere else, and somebody is on it before anything else merges (#558: five merges on a red `main`).
7. Before a release, a Tester checks the candidate while a `shifu-release` agent prepares the pull request for the
   Release manager. The release pull request is reviewed and merged as in steps 5 and 6. When the conditions of
   AGENTS.md rule 3 hold, the Release manager then tags, publishes and, after checking them again, approves the
   update run, has the Tester run the post-release on-screen check, and then tells Eddie once what went out, what
   the check showed and what could not be verified. When one fails, the Tester's
   report goes to Eddie first; the tag and the update each wait for his yes.

## The standing loop

Eddie confirmed this on December 14, 2026 ("yes to all"), after a day in which he was asked about ten one-word
questions for steps the rules already allowed. The Lead keeps work moving without him, and asks only what is his.

1. **Pick the next piece of work** without asking, in this order: P0 and P1 issues; what Eddie asked for; the next
   step of the goals he has confirmed. Nothing else is built without his word, a batch of P2 fixes included (Eddie,
   December 23, 2026): other bugs and ideas go, ranked, on the list on issue #454. When the goals are done, the Lead
   reports and stops.
   Before picking, every check sweeps for work that is waiting on no one: open non-draft pull requests with no
   independent review at their current head, whoever opened them, get their review in that check; unclaimed P1 and P2
   issues are listed with their ages. No background job (an eval, a review, a build) holds this up.
2. **Build, review, merge** as in "How a piece of work moves": no question to Eddie.
3. **Release by default** under AGENTS.md rule 3, with everything that rule requires (the release claim, the
   Tester's report without P0 or P1, no open P0 or P1, and the checks again just before approving the update): tag,
   publish and approve the update without asking, have the Tester run the post-release on-screen check, then tell
   him once what went out and, for each thing he asked for, how long it took from his message to the update. A release
   that comes to need his yes stays on that path, and its update waits for his separate yes.
4. **Repeat** until nothing is left in step 1 that does not need Eddie. When he has started the Lead with `/loop`,
   it paces itself and carries on between his messages; otherwise it carries on while it has work in hand.

The Lead stops for Eddie only for: a product choice (anything a design lists as an open question, such as what a
feature does or how it looks); rules, money, credentials, and messages sent outside under his name; anything
unexpected in a release, or a P0 or P1 found after one; and something only a person can check on screen when the
next step depends on it.

When it asks, it asks once: the questions wait until the work that does not need him is done or blocked, then go in
one message with a recommendation for each, so that one reply answers them all. Work that does not depend on the answer keeps
going. When a batch ships, the report says what went out, what is not verified, and what needs his eyes on screen.

### Checks Eddie added on December 16, 2026

After an evaluation of how the team builds and tests (issue #454), Eddie said yes to these, and changed one the same day:

- **One builder at a time on the same screen.** Two builders changing the same view in parallel cost four extra
  review rounds on #441. Work on one screen goes to one builder, in order.
- **A real-agent smoke test before each release.** `scripts/dev/smoke-real-agents.sh` runs real Claude Code and Codex
  in a temporary `SHIFU_HOME` on a private tmux, on the release commit, before the tag. Its full summary goes on the
  release pull request (docs/RELEASING.md). It spends a little API usage, which Eddie approved for this purpose.
- **The team checks, Eddie gives feedback** (Eddie, later the same day: "i need u to check everything for me not let
  me do the work or simply verify, but feedback and based on my feedback to finish"). He is not handed a list of
  things to try. After each release the Tester checks the release's new things the way a person would on screen, in
  a headless browser against a temporary `SHIFU_HOME` with real agents where needed, and the report shows him what
  it saw, with screenshots. What only a real macOS screen can show (native notifications, focus, Finder drags) is
  listed as not verified, never handed to him. He answers with feedback, and the team finishes from it.
- **An eval every two days.** The Lead posts the next "Eval N" comment on issue #454, measuring the same eight things
  each time for the pull requests merged since the last one, says what improved and what did not, and picks at most
  two changes for the next period.
- **No "still waiting" messages.** The Lead writes to Eddie when something changed, not to say that agents are still
  running.

### Changes picked in the evals

Each eval on issue #454 picks at most two changes for the next period. The ones that change how the team works are
kept here.

- **Eval 1 (December 17, 2026): one owner per screen across sessions, and no orphaned pull requests.** #468 and #471
  changed the same sidebar section from two sessions at once, and two pull requests (#470, #468) were left as drafts
  with no note when the session that owned them ended.
  - Before a Builder starts, the Lead lists the open pull requests that touch the same paths, other sessions'
    included, for example
    `gh pr list --state open --limit 200 --json number,headRefName,files --jq '.[] | select((.files | length) >= 100 or any(.files[]; .path | startswith("app/src/"))) | "#\(.number) \(.headRefName) \(.files | length) files"'`
    with the paths of the planned change. GitHub returns at most 100 files of each pull request, so the query also
    lists every pull request at that limit: for those, check `gh pr diff <n> --name-only`. If one is open on the
    same paths, the work goes to its owner, or waits until it merges.
  - A session Eddie asks directly for a change where a pull request is already open does not open a second one: it
    asks the owner to take the change, or builds on that pull request once the owner has handed it over in a comment
    there. Until then the change waits.
  - A session that ends or hands work off first comments on each open pull request it owns: its state, what is
    left, and its workspace's name (not a full path: the repository is public). Step 1 of the standing loop starts by reading the open drafts, and a draft whose owner
    has ended is picked up like any other work. A release pull request is the exception: its claim passes only as
    CONTRIBUTING.md section 5 says.
- **Eval 2 (December 18, 2026): stop review spirals early, and finish a release before calling it done.** #478, a P2,
  grew to 19 files and nine independent reviews, each blocking on a new case of one family (cleanup armed on a path
  the test did not create); builders ran nine and six Codex self-review rounds on #468 and #475. 0.4.31 was announced
  before the post-release on-screen check, and the Lead sent Eddie dozens of replies that only said work was still
  running.
  - A Builder runs `codex review` at most twice. It ranks what the second run reports under AGENTS.md rule 4 (a
    finding from reading code is P3 unless someone has seen it happen, or it is a security hole or a way to lose
    data), fixes the P0s and P1s that are left without a third run, and names them in its report to the Lead. The
    independent review then judges the head as always.
  - After two independent reviews that block on the same family of finding, the Lead does not send the pull request
    round again unchanged: it has the Builder remove the family by design (for cleanup: create, then arm; act only
    in what this process created), or cuts the change back to its issue. If neither ends it, the Lead asks Eddie.
  - A release is done when the feed offers it, the site serves it, and the Tester's post-release on-screen check
    with screenshots is in. The smoke test runs on the release commit, as docs/RELEASING.md says. The Lead tells
    Eddie once, then.
  - A pull request description never contains "close", "fix" or "resolve" followed by an issue number unless it
    means it: GitHub closes the issue even when the sentence says it does not.
- **Eval 3 (December 18, 2026): fewer hours from issue to merge.** Eddie: "really need to improve efficiency".
  #478 took 4 h 15 min from its pull request opening (4 h 37 min from its issue) and ten independent reviews, #496
  3 h 49 min from its issue and four; each round was a fix, the full local suites, a fresh review and a 12–15 minute CI browser job, one after another. #496's first design held and replayed
  every mouse gesture; the one that passed changes only a plain click. The 0.4.32 package check took 83 minutes,
  part of it rebuilding 0.4.31 to compare (the Lead estimated about 40 minutes, Codex about 7; the next release
  measures it). An independent Codex read of the same raw data agreed that #478 and #496 drew 12 of the 15 blocked
  reviews and that patching each new case, instead of redesigning, was the waste; it also found that the Builders'
  own Codex runs caught real problems on #496 and #498, and that #498 sat about 46 minutes waiting for #493. Then the
  Codex run for this eval sat two days waiting for input that never came, and the Lead waited on it while a P2 was
  open. Changes:
  - Smallest design first. For a change to mouse, keyboard or timing handling, or to cleanup of files and processes,
    the brief says that only the case the issue names changes and every other path stays on main's code; the Builder
    puts that design in three lines in the draft's description before writing the code, and the Lead checks it.
  - The cut comes at the first blocking review, not the second, when its finding is a new case of a mechanism the
    pull request itself added: the Builder removes the mechanism or narrows it to the issue's case, instead of
    patching the case.
  - A Builder runs `codex review` once (Eval 2 allowed two), at the same time as its full suites. After an
    independent review, a fix round reruns the unit suites and the scene files the fix touches; CI runs the full
    browser list.
  - The package check measures the last release from its published zip and never builds it.
  - CI runs the desktop browser scenes in parallel jobs (#501).
  - A background `codex exec` outside `review-pr.sh` gets `< /dev/null` and a time limit, and the Lead checks within
    a minute that it is working. Waiting on one background job never holds up other open work.
  - The next eval checks whether one Builder `codex review` lets more through to the independent review; if blocked
    reviews rise, the second run comes back.
  - Goals, measured at every eval on #454 over the pull requests merged since the last eval (the bracketed figure is
    the baseline, from the 20 pull requests merged on December 18, 2026, UTC):
    1. A P1 or P2 fix started the day it is filed merges within 1.5 hours, as a median [3.2 h over 7 issues], and
       none takes over 3 hours without the Lead cutting it back or asking Eddie [4 of 7 did].
    2. Blocked independent reviews average at most 0.5 per merged pull request [0.75: 15 over 20], and none needs
       more than three reviews [#478 needed ten, #496 four].
    3. The slowest CI check of a push takes at most 6 minutes [12.4–15.4 min].
    4. A Builder marks a P2 fix ready within an hour of starting [80–116 min].
    5. A release is offered in the app within 90 minutes of its pull request opening, and the package check takes
       at most 30 minutes [83 min].
    6. Speed does not cost quality: no P0 or P1 reaches a release, and the P2s that Eddie or the post-release check
       find after a release do not rise [0.4.31: three, #491, #494 and #495].
  - How each goal is read, so every eval counts the same way:
    - Issue to merge: the issue's opening to the merge of the pull request that closes it.
    - A blocked review: an independent review on the pull request that does not end `Verdict: ready to merge`.
    - Builder time: the Lead's `Taking this` comment on the issue to the pull request's ready-for-review event.
    - CI: the slowest check of each push, from `gh run view`.
    - Release: the release pull request's opening to the approval of its `update-feed` run. The package check's
      start and finish times are in its report, which the Lead posts on the release pull request.
    - A cut or an ask: the Lead comments on the pull request, starting `Scope cut:` or `Asked Eddie:`, when it
      happens, so the three-hour exception can be checked.
- **Eval 4 (December 22, 2026): fast work, slow pickup.** Both reads are on #454. Over the 7 pull requests merged
  from December 19 to 22, goals 2, 3 and 4 and the package-check half of goal 5 were met (0.14 blocked reviews per
  merge, CI at most 5.7 minutes, Builders ready in 27 and 35 minutes, the package check in 7.5 minutes); how soon
  the release was offered in the app could not be measured, because Eddie held it; nothing reached users. The time
  went before work started: P2 #499 waited 43.6 hours to be claimed while the Lead waited on a stuck background eval,
  and #509, opened on Eddie's direct ask by another conversation, waited 50 hours for its review. A P1 found from use
  (#511, idle sleep cancels computer-use approvals) came from a health check of the installed app, not from the
  team's own checks. The two changes picked:
  - **Pickup.** The standing loop's sweep (step 1): ready pull requests without a review at their head, and unclaimed
    P1 and P2 issues, at every check. Measured by a seventh goal: no P1 or P2 waits over 4 hours to be claimed, and
    no ready pull request waits over 4 hours for its independent review [#499: 43.6 h; #509: 50 h].
  - **Usage health.** At each eval and after each release, the Lead reads the installed app's health scorecard
    (sleep, grants, refusals, CPU, failed commands, from Shifu's own logs; kept outside this repository by the
    Commander conversation) and files what it finds, ranked like any other bug.
  - How the seventh goal and goal 4 are read: a claim is a `Taking this` line anywhere in a Lead comment on the issue
    (Eval 4's first count missed one that ended a longer comment); pickup is the issue's opening to that claim; review
    wait is the ready-for-review event (or the pull request's opening, when it was opened ready) to the first
    independent review. An issue still unclaimed, or a pull request still waiting, at the eval counts up to the eval.
  - Candidates for Eval 5, not adopted now: a release held after its pull request merges takes its link edits back
    through a reviewed pull request with the site rebuilt (the links pointed at the unpublished 0.4.33 download for
    15.5 hours, until #510); withdrawing settled questions to Eddie, once #518 exists; counting Builder self-review
    runs apart from independent reviews (#505 recorded two).
  - Kept: independent review, smallest design first, the cut at the first block, one Builder `codex review` (too
    few pull requests to judge it yet).
- **Eval 5 (December 23, 2026): five changes took three quarters of the time.** Both reads are on #454. Of the 35
  changes merged since Eval 4, not counting the release, five (#546, #547, #549, #566 and #580) took 35.1 of the 46.5
  hours from opening to merge, and 26 of the 39 blocked reviews. All five change a list, a tab or the keyboard while
  the person is using it, so each review found one more bad moment for a press, typed text or the focus. And 11 of the
  36 merges, the release included, were neither asked for nor something Eddie would notice. He confirmed these changes
  on December 23 and 24:
  - **Work starts from Eddie's word**: step 1 of the standing loop. The seventh goal's four hours now count for P1
    issues and for what Eddie asked for; a P2 waiting for his word is not late.
  - **One role, one job, then the agent ends**: steps 3 and 5 of "How a piece of work moves". Every step of an agent
    reads its whole conversation again, and Builders woken up for later rounds ended at 243,000 to 364,000 tokens,
    against 116,000 and 140,000 for two fresh ones with an exact brief. That is a hint and not proof: the fresh ones
    also had the clearer briefs.
  - **The rule and the random walk come before the first review.** For a change to a list, a tab or the keyboard, the
    brief says in one sentence, without an exception, what must always hold. Before its Codex review the Builder
    writes a seeded random walk over what the person and the agents can do, which checks that sentence after every
    step and counts the states it reached. On #580 the walk came after three blocked reviews, and the rule still
    allowed one exception: the fourth review blocked on exactly that one, and without it the next review passed.
  - **An eighth goal: what Eddie asks for reaches him within a day**, from his message to the approval of the
    `update-feed` run that offers it. The Lead reports it per request with each release.

## What every role keeps to

- **Eddie's screen is his.** No window opens or comes to the front, nothing takes keyboard focus, no app he may be
  using is clicked, typed into, restarted or reinstalled, and no macOS permission prompt appears without him being
  told first. Checks are headless. What can only be seen in the real app goes under "Not verified", and the Lead asks
  Eddie before anything needs his screen.
- **The running Shifu is not a test fixture** (AGENTS.md rule 5). Every test command goes through
  `scripts/dev/isolated-test.sh`, for example `scripts/dev/isolated-test.sh cargo test`.
- For one frontend check of a clean commit, run `scripts/dev/check-frontend.sh`. It uses the isolation wrapper,
  builds the remote module, runs `npm ci`, the app tests and the frontend build in a temporary copy of HEAD.
  Use rustup, Cargo and Node 22.12 or later in the 22.x series. Supply the matching `wasm-bindgen`
  in `target/remote-tools/bin`, on PATH or as an executable path.
  For uncommitted edits or a build you want to keep, use the usual commands in the worktree.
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
already known or ruled out, the files worth reading, and what to report back. For a change to a list, a tab or the
keyboard it states the rule in one sentence (Eval 5). It does not hand a Reviewer or a Tester the answer the Lead
expects: they are given the questions and the diff, and reach their own view.
