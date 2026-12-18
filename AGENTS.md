# Rules for agents working on Shifu

[CONTRIBUTING.md](CONTRIBUTING.md) has the details and the reasons. These are the rules that have been broken before:

1. **Work starts from an issue you have claimed** (label `in progress`, comment `Taking this: <session> on <Mac>`).
   One branch and one pull request per issue, with `Closes #<issue>` in its description. The one exception: a change
   Eddie asked for directly needs no issue, and its pull request says that he asked.
2. **Nothing merges without an independent review of the current head commit.** The reviewer did not write the
   change: it is a reviewer session Eddie has named, or a fresh agent that is given the pull request and its diff and
   not the author's conclusions (a fork of the author, or an agent briefed with the author's verdict, does not count).
   The review is posted on the pull request, says which head commit it read and who reviewed, and ends with
   `Verdict: ready to merge`. Then, with every CI check green (`gh pr checks`), merge exactly that commit:
   `gh pr merge <n> --squash --match-head-commit <sha>`. Never `--auto`, never `gh pr update-branch`, and never an
   unreviewed pull request, yours or anyone else's.
3. **A release goes out by default once a version's work is merged, and for no other reason.** Eddie's standing word
   (December 9, 2026): releasing is "default" and a "must" after every big version change, and he is not asked each
   time. Asked the same day whether the default also covers offering each release to installed apps, he answered "yes".
   The release pull request merges like any other, under rule 2, always. Under a release claim on it, the Release
   manager then tags and publishes without asking first when both of these hold: changes a user will notice have merged
   since the last release; the Tester's report on the candidate has no P0 or P1, and no P0 or P1 issue is open. The
   claim says which way the release goes out: by default, or on Eddie's yes; a default release that comes to need his
   yes at any step is recorded on the release pull request as switched, and does not switch back. For a release that
   went out by default from claim to publishing, the Release manager approves its `update-feed` run after checking
   again, just before approving, that no P0 or P1 is open and that the build, signing, notarization and package checks
   went as expected; the approval comment says so, and Eddie is told when it is out. When a condition fails or anything
   is unexpected, ask Eddie first. A release that went out on his yes stays on that path: his yes to tag and publish it
   is not a yes for its update, and its feed run is approved only on his yes for that release's update, quoted with its
   date in the approval comment, whatever has changed since. Ask him too before withdrawing a release or moving the feed
   back. Do not push a `remote-v*` tag or create a release for any other reason, test builds included, and never bypass
   the `update-feed` environment, though the shared GitHub account would let you.
4. **Rank everything P0 to P3 and finish P0 and P1; that is done** (Eddie, 2026-12-07). Bugs get the label, as
   CONTRIBUTING.md section 6 defines them; review findings, open pull requests and issues are ranked the same way
   each time they are looked at. Only P0 and P1 are fixed right away. A review ranks each finding; when none at P0
   or P1 is left, it ends `Verdict: ready to merge` and lists the P2 and P3 ones, which stay in the pull request and
   are not fixed there unless the author is already changing that code. A finding from reading code is P3 until
   someone has seen it happen, unless it is a security hole or a way to lose data. A reviewer's non-blocking note
   is not a new issue unless it is P0 or P1.
5. **Tests never touch the Shifu that is running on the machine**: use a temporary `SHIFU_HOME` and a private tmux
   socket, with `SHIFU_SOCKET`, `TMUX`, `TMUX_PANE` and `SHIFU_ID` unset. Never stop, restart or pair the relay.
6. If `git config --get shifu.rules` names a file, read and follow it as well: it holds working rules that are not
   committed to this public repository. `shifu workspace create` no longer writes pointers to it here, because this
   file and `CLAUDE.md` already exist.

When several agents work together, [docs/DEV-TEAM.md](docs/DEV-TEAM.md) says who does what (lead, scout, builder,
reviewer, tester, release manager); each role's brief is a file in `.claude/agents/`.
