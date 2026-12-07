# Rules for agents working on Shifu

[CONTRIBUTING.md](CONTRIBUTING.md) has the details and the reasons. These are the rules that have been broken before:

1. **Work starts from an issue you have claimed** (label `in progress`, comment `Taking this: <session> on <Mac>`).
   One branch and one pull request per issue, with `Closes #<issue>` in its description. The one exception: a change
   Eddie asked for directly needs no issue, and its pull request says that he asked.
2. **Nothing merges without an independent review of the current head commit.** The reviewer did not write the
   change: it is a reviewer session Eddie has named, or a fresh agent that is given the pull request and its diff and
   not the author's conclusions (a fork of the author, or an agent briefed with the author's verdict, does not count).
   The review is posted on the pull request, says which head commit it read and who reviewed, and ends with
   `Verdict: ready to merge`. Then, with the four CI checks green, merge exactly that commit:
   `gh pr merge <n> --squash --match-head-commit <sha>`. Never `--auto`, never `gh pr update-branch`, and never an
   unreviewed pull request, yours or anyone else's.
3. **Tags, draft releases and publishing happen only when Eddie says so**, under a release claim on the release pull
   request. Do not push a `remote-v*` tag or create a release for any other reason, test builds included. The
   `update-feed` deployment of a release Eddie already approved may be approved by the session that ran or is
   finishing that release (Eddie, 2026-12-07); never approve or bypass it for anything else.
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
