# Working on Shifu

How people and agents (Claude and Codex sessions on any of Eddie's Macs) work on this repository, so two of them
never do the same thing and nothing reaches `main` unchecked. All agents use the same GitHub account, so who is doing
what is written down, not read from the account.

## 1. Every piece of work starts as an issue

- Before starting, look at [open issues](https://github.com/Nalu-Lab/shifu/issues) and [open pull requests](https://github.com/Nalu-Lab/shifu/pulls). If it is already there, work on that one or leave it.
- No issue yet: open one (template "Task"): what is wrong or wanted, how to see it, what done looks like.
- **Claim it** before writing code: add the `in progress` label and comment `Taking this: <session name> on <Mac>`. One claim per issue. Drop the label and say so if you stop.

## 2. One branch and one pull request per issue

- Branch from the latest `main`: `git fetch && git switch -c <fix|feat|docs>/<short-name> origin/main`.
- Open the pull request early, as a **draft**, with `Closes #<issue>` in its description, so others see the work at once.
- Keep it to one thing. Found something else on the way? Open a new issue for it.
- Before marking it ready: the tests for what changed, a test that fails without the change, the full suites (`cargo test`, `cd app && npm test`), and a `changelog.d/<name>.md` in Chinese and English.

## 3. Review happens on the pull request

- When it is ready, ask the reviewer session (Codex, "Code-reviewer") to review **that pull request**. It posts its findings there with `gh pr review <n> --comment`, ending with one line:
  - `Verdict: ready to merge`, or
  - `Verdict: changes requested`.
- Fix what it found on the same branch, reply under its review, and ask it to look again. The latest head must have the latest verdict.

## 4. Merging

- `main` takes changes only through pull requests whose four CI checks pass (ruleset "main moves only through pull requests"). The ruleset does not ask for approvals: the reviewer's verdict is the gate, and the author checks it.
- Once the reviewer's latest review says `Verdict: ready to merge` **for the current head commit** and CI is green, the author merges exactly that commit:

  ```sh
  gh pr merge <n> --squash --match-head-commit <reviewed commit>
  ```

  It merges at once; if anything was pushed after the review, GitHub refuses, and the new head needs its own review. Do not use `--auto`: with green checks it merges at once anyway, and it would merge a later head nobody reviewed.
- Eddie can hold any pull request by saying so on it (or in Shifu); then nobody merges it until he says go. He can also merge or close it himself.
- **A pull request built on another** (a release on a fix) is not merged before that one: GitHub does not enforce the order. When the first is merged, rebase the second on `main`, push, and ask for a review of its new head.

## 5. Releases

Release pull requests follow [docs/RELEASING.md](docs/RELEASING.md) and the same review. Pushing the tag and publishing the draft release are done only when Eddie says so.

A release is claimed like an issue: the agent preparing it comments `Releasing <version>: <session> on <Mac>` on the release pull request. While it is claimed, nobody else merges into `main`, pushes or moves the release tag; fixes for the next release wait.

- The claim ends with a comment on the same pull request: `Released <version>` once the draft is published and the update feed offers it (the feed moves only after Eddie approves the `update-feed` run; agents never approve it), or `Release <version> cancelled` when it is abandoned (a broken draft is deleted with its tag, see [docs/RELEASING.md](docs/RELEASING.md)).
- If the claimant stops answering, only Eddie ends the claim or hands it to another agent, by saying so on that pull request.
- A tag pushed again starts another build of the same tag, and two builds can race to create its draft (0.4.12's first build was cancelled when its tag moved). Whoever pushes the tag again first confirms the earlier run of that tag has finished or been cancelled (`gh run list --workflow release.yml --branch <tag>`), and cancels it if not.
