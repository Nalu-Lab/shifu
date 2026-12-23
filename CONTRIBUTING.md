# Working on Shifu

How people and agents (Claude and Codex sessions on any of Eddie's Macs) work on this repository, so two of them
never do the same thing and nothing reaches `main` unchecked. All agents use the same GitHub account, so who is doing
what is written down, not read from the account.

## 1. Every piece of work starts as an issue

- Before starting, look at [open issues](https://github.com/Nalu-Lab/shifu/issues) and [open pull requests](https://github.com/Nalu-Lab/shifu/pulls). If it is already there, work on that one or leave it.
- No issue yet: open one (template "Task"): what is wrong or wanted, how to see it, what done looks like. The one exception: a change Eddie asked for directly needs no issue, and its pull request says that he asked.
- A bug gets a priority label, `P0` to `P3` ([section 6](#6-priorities)). It decides whether the bug is fixed now, in a batch, or only when someone is already in that code.
- **Claim it** before writing code: add the `in progress` label and comment `Taking this: <session name> on <Mac>`. One claim per issue. Drop the label and say so if you stop.

## 2. One branch and one pull request per issue

- Branch from the latest `main`: `git fetch && git switch -c <fix|feat|docs>/<short-name> origin/main`.
- Open the pull request early, as a **draft**, with `Closes #<issue>` in its description, so others see the work at once.
- Keep it to one thing. Found something else on the way? Open a new issue for it.
- Tests never touch the Shifu that is running on the machine: a temporary `SHIFU_HOME`, a private tmux socket, and `SHIFU_SOCKET`, `TMUX`, `TMUX_PANE` and `SHIFU_ID` unset. Never stop, restart or pair the relay.
- Tests leave nothing behind. A test's files go in `common::test_dir::root()` or a `TestDir` (`tests/common/test_dir.rs`; the unit tests reach it as `crate::test_common::test_dir` and `crate::test_dir`): that is `<temp>/shifu-tests/<pid>/`, removed when the test process exits, and a folder a killed process left there is removed by a later run once it is a day old. Nothing takes a path it did not just make: a `TestDir` elsewhere is made with `TestDir::create`, which fails when anything is there already. A tmux server a test starts is held by a `TmuxServer` guard, which makes a new, empty folder of its own (`mkdtemp`, mode 700) and acts nowhere else: no guard is ever given a folder it did not make. The folder is made in the inherited `TMUX_TMPDIR` when that is an existing folder of this user's and the socket's path stays within what tmux can use (when it is itself a guard's folder, beside it), else in `/tmp`; nothing else in that base is used or removed. The test gives the folder as `TMUX_TMPDIR` to every tmux command for the server and to every process it hands the server to (`TmuxServer::env`, `TmuxServer::tmux`), child test processes included: a child starts the server there and holds no guard, and the parent's guard ends what the child left once the child has ended, whether it passed, panicked or was killed. The code under test keeps naming the server by `-L <name>`, and tmux puts its socket in that folder. When dropped, the guard (`test_dir::take_down`) first looks at every entry in its folder with `lstat`, and goes on only if the folder holds nothing but `tmux-<uid>/` with the server's own entries, named exactly (byte for byte, as a filesystem that ignores case resolves `Work` and `work` to the same file): its socket, a socket, and `<name>.lock` and Shifu's `<name>.shifu-start.lock`, regular files, each with one link. Anything else (a link, a hard link, a folder where a lock goes, another entry) is refused, nothing is done, and the test fails. Then it ends the processes in the server's panes (each pane's process group), stops the server, and removes the socket and locks with `unlink` and the two folders with `rmdir`: nothing is followed through a link or removed recursively. A server that did not stop keeps its socket and folder. A guard is refused, before anything is made, unless the server's name is made only of letters, digits, `.`, `_` and `-` (so it holds no `/`), is not `.` or `..`, and is at most 64 long, since tmux puts the socket at `tmux-<uid>/<name>` as given. A test process killed outright runs no guard. When its guards' folders were made in the wrapper's private tmux folder (under `scripts/dev/isolated-test.sh`, for a process that inherited it and a socket path short enough), the wrapper, as it exits, stops each server whose socket is in that folder, at any depth, and removes the folder. It has limits: it skips a socket with more than one hard link, and it stops a server only with a tmux that can talk to it, trying Homebrew's, `/usr/local`'s and the one on `PATH`, so a server of another version runs on, its socket removed with the folder. Otherwise the folders stay where they were made: in the inherited `TMUX_TMPDIR` when it could be used, else in `/tmp`. A process started with `common::clean_env`, which passes no `TMUX_TMPDIR` on, makes them in `/tmp` (the test runs of `tests/memory.rs`'s sentinel test, for one). A process that a hangup does not end (it ignores SIGHUP, and so do the children it starts) and that is in no live pane by then (its pane's process was ended alone, or the pane was given another) is ended by its process group, recorded in a `ProcessGroups` when the test starts it: by the ids recorded, never by name, and not when the group's leader runs with another start time than recorded (its id has gone to another process). `tests/memory.rs`, `tests/app_new_session.rs` and `tests/test_dirs.rs` start their child test processes and tmux servers with `common::clean_env` (`tests/common/mod.rs`), directly or from a child that was: an environment cleared but for five variables, `PATH`, `TMPDIR`, `LANG`, `LC_ALL` and `LC_CTYPE`, with `HOME` a folder of the test's own, and the server's folder (`TMUX_TMPDIR`) and the `SHIFU_*` values the test sets itself (and `SHELL`, where Shifu opens a terminal, which runs `$SHELL -l` and otherwise `/bin/zsh`, which Linux runners lack; without it tmux runs pane commands with the account's own shell), so a variable inherited from whoever ran the tests does not reach those children or their panes. The other test files still pass their environment on. A child test process writes and starts nothing until it is shown that its parent issued it its home and server (`test_dir::issued`): the parent makes the home by its real path with `create_dir` and, before it starts the child, a note in it with `create_new` (`test_dir::issue`) naming its own process id, the server and the server's folder; the child checks that `SHIFU_HOME` is named by its real path (no link anywhere in it), and that the note there names its parent, its `SHIFU_SOCKET` and its `TMUX_TMPDIR`. The children of `tests/memory.rs`, `tests/app_new_session.rs`, `tests/launch_token.rs`, `tests/session_name_collision.rs`, `tests/terminal.rs`, `tests/resume_status.rs` and `tests/session_records.rs`, and the app crate's `agents`, `folder_access` and `taskgoals` tests do this (where a child's tmux is a script, no server starts, and the guard's folder is where Shifu keeps its start lock); so do the fake agents in `tests/memory.rs`'s and `tests/app_new_session.rs`'s panes and the tests in `tests/task_signoffs.rs`'s panes (`tests/common/child.rs`), which find their test's process id in the socket's name. No variable names a file for them to write, and a fake agent writes only new files, under names of its own in that home. In `tests/memory.rs` the parent also ends the groups a killed child wrote down. The child entry points of other test files do not check what they are given yet. `tests/test_dirs.rs` fails on a test that uses `std::env::temp_dir()` directly. The helper exists only in test builds: production code keeps `std::env::temp_dir()`. The desktop app's Rust is compiled on pull requests by the "Desktop frontend (test + build)" check, on Linux, where the macOS-only code is left out: before pushing a change to `app/src-tauri`, run `cargo check --locked --all-targets --manifest-path app/src-tauri/Cargo.toml` on the Mac too.
- Before marking it ready: the tests for what changed, a test that fails without the change, the full suites (`cargo test`, `cd app && npm test`, and `cargo test --manifest-path remote/Cargo.toml` when `remote/` changed), and a `changelog.d/<name>.md` in Chinese and English.

## 3. Review happens on the pull request

- When it is ready, get a review of **that pull request** from a reviewer that did not write the change: a reviewer session Eddie has named, or, when none is named, a fresh agent that is given the pull request and its diff and not the author's conclusions. The review is posted on the pull request with `gh pr review <n> --comment`, says which head commit it read and who reviewed, and ends with one line:
  - `Verdict: ready to merge`, or
  - `Verdict: changes requested`.
- Fix what it found on the same branch, reply under its review, and ask it to look again. The latest head must have the latest verdict.
- A finding the reviewer marks non-blocking is the author's call: fix it in the same pull request if it is one or two lines, otherwise leave it. It does not become a new issue unless it is P0 or P1.
- An agent does not merge a pull request with no review, however small and however green, whoever wrote it. (Eddie can merge anything himself, see section 4.)

## 4. Merging

- `main` takes changes only through pull requests whose four required CI checks pass (ruleset "main moves only through pull requests"). The fourth, "shifu web runtime (real headless Chromium)", passes only when each of the parts it runs in has, and `gh pr checks` lists those parts too: every check it lists is green before a merge. The ruleset does not ask for approvals: the reviewer's verdict is the gate, and the author checks it.
- Once the reviewer's latest review says `Verdict: ready to merge` **for the current head commit** and CI is green, the author merges exactly that commit:

  ```sh
  gh pr merge <n> --squash --match-head-commit <reviewed commit>
  ```

  It merges at once; if anything was pushed after the review, GitHub refuses, and the new head needs its own review. Do not use `--auto`: with green checks it merges at once anyway, and it would merge a later head nobody reviewed. Do not use `gh pr update-branch` either: it puts a new head on the pull request that nobody reviewed.
- Eddie can hold any pull request by saying so on it (or in Shifu); then nobody merges it until he says go. He can also merge or close it himself.
- **A pull request built on another** (a release on a fix) is not merged before that one: GitHub does not enforce the order. When the first is merged, rebase the second on `main`, push, and ask for a review of its new head.

## 5. Releases

Release pull requests follow [docs/RELEASING.md](docs/RELEASING.md) and the same review. Pushing the tag and publishing the draft release are done by the Release manager: by default once the conditions of [AGENTS.md](AGENTS.md) rule 3 hold (Eddie's standing word of December 9, 2026), and otherwise only when Eddie says so. Merging the release pull request always needs the review of section 3 and the checks and merge command of section 4.

A release is claimed like an issue: the agent preparing it comments `Releasing <version>: <session> on <Mac>` on the release pull request, and says there whether it goes out by default (rule 3's conditions hold) or on Eddie's yes (quoted). If a release claimed as default comes to need Eddie's yes at any step before the feed moves, the claimant says so in a new comment there, and the release stays on that path. While it is claimed, nobody else merges into `main`, pushes or moves the release tag; fixes for the next release wait.

- The claim ends with a comment on the same pull request: `Released <version>` once the draft is published and the update feed offers it (the feed moves only after the `update-feed` run is approved: by Eddie, or by the claimant as AGENTS.md rule 3 allows: for a release that went out by default at every step, after checking again that the conditions hold; for one that needed Eddie's yes at any step, only on his yes for this release's update; the approval comment says which), or `Release <version> cancelled` when it is abandoned (a broken draft is deleted with its tag, see [docs/RELEASING.md](docs/RELEASING.md)).
- If the claimant stops answering, only Eddie ends the claim or hands it to another agent, by saying so on that pull request.
- A tag pushed again starts another build of the same tag, and two builds can race to create its draft (0.4.12's first build was cancelled when its tag moved). Whoever pushes the tag again first confirms the earlier run of that tag has finished or been cancelled (`gh run list --workflow release.yml --branch <tag>`), and cancels it if not.

## 6. Priorities

Bugs are labelled so that fixing them does not become a loop of audits, fixes and notes on the fixes.

| Label | What it is | What happens |
|---|---|---|
| `P0` | Data loss, a security hole someone can use, the app will not start, or a broken release | Fixed now and shipped as a hotfix |
| `P1` | A core flow is broken in normal use, seen happening by a user or by us, with no easy workaround | Fixed before the next release |
| `P2` | A real bug that needs unusual timing or setup, or has an easy workaround | Filed and fixed in batches; never blocks a release |
| `P3` | Hardening, a finding from reading code that nobody has seen happen, or a test-only problem | Filed; fixed only by someone already working in that code |

- The labels are for bugs. A pull request needs none; it fixes an issue that has one.
- A finding from reading code starts as `P3`. It moves up only when someone reproduces it by running, and says how. The exception is a security hole or a way to lose data: it gets the level its harm would have, and reproducing it is the first step of the fix, not a condition for it.
- An issue that lists several findings takes the level of its highest one.
- A test that fails in CI with no fault in the code is `P3` while a rerun passes, and `P1` once it keeps pull requests from merging.
- A reviewer's non-blocking note stays in its pull request. It is filed only if it is `P0` or `P1`.
- A review ranks every finding with these levels. Only `P0` and `P1` findings block a merge: once none is left, the
  review ends `Verdict: ready to merge` and lists the rest, which the author fixes only if already changing that code.
- Open pull requests and issues are ranked the same way whenever they are triaged; finishing the `P0` and `P1` ones
  is the bar, not clearing the list.
- Only `P0` and `P1` are picked up as soon as they are filed. `P2` waits for a batch; `P3` waits for a reason to be in that code.
- An audit is filed as one issue with a list, not one issue per finding, until a finding is reproduced.
- A release goes out when no `P0` or `P1` is open against it. Open `P2` and `P3` issues do not hold it.
