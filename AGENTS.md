# Rules for agents working on Shifu

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change anything; it is the full text. These are the rules that
have been broken before:

1. **Work starts from an issue you have claimed** (label `in progress`, comment `Taking this: <session> on <Mac>`).
   One branch and one pull request per issue, with `Closes #<issue>` in its description.
2. **Nothing merges without an independent review of the current head commit.** The review is posted on the pull
   request by a session or agent that did not write the change, and ends with `Verdict: ready to merge`. Then, with
   the four CI checks green, merge exactly that commit: `gh pr merge <n> --squash --match-head-commit <sha>`.
   Never `--auto`, never `gh pr update-branch`, and never your own unreviewed pull request.
3. **Tags, draft releases and publishing happen only when Eddie says so**, under a release claim on the release pull
   request. Do not push a `remote-v*` tag or create a release for any other reason, test builds included.
4. **Every bug gets a priority label, P0 to P3**, as CONTRIBUTING.md section 6 defines them. Only P0 and P1 are fixed
   right away. A finding from reading code is P3 until someone has seen it happen. A reviewer's non-blocking note is
   not a new issue.
5. **Tests never touch the Shifu that is running on the machine**: use a temporary `SHIFU_HOME` and a private tmux
   socket, with `SHIFU_SOCKET`, `TMUX`, `TMUX_PANE` and `SHIFU_ID` unset. Never stop, restart or pair the relay.
6. If `git config --get shifu.rules` names a file, read and follow it as well: it holds working rules that are not
   committed to this public repository.
