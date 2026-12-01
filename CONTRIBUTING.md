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

- `main` takes changes only through pull requests whose four CI checks pass (ruleset "main moves only through pull requests").
- Once the latest head has `Verdict: ready to merge` and CI is green, the author turns on auto-merge: `gh pr merge <n> --auto --squash`. GitHub merges when the checks finish. Eddie can stop any of them by turning auto-merge off, or merge or close himself.
- Pull requests built on another (a release on a fix) wait for that one; auto-merge on both merges them in order.

## 5. Releases

Release pull requests follow [docs/RELEASING.md](docs/RELEASING.md) and the same review. Pushing the tag and publishing the draft release are done only when Eddie says so.
