#!/bin/sh
# The independent review of a pull request (CONTRIBUTING.md section 3), by a fresh Codex session that is given
# the pull request and its diff and nothing of the author's conclusions. It reads the code read-only, and its
# review is posted on the pull request only if it ends with a verdict line.
# Usage: scripts/dev/review-pr.sh <pr number> <worktree at the pull request's head> [what else to look for]
# The reviews are kept in $SHIFU_REVIEW_DIR (default: a shifu-reviews folder in the temporary directory).
set -eu
if [ $# -lt 2 ]; then
  echo 'usage: scripts/dev/review-pr.sh <pr number> <worktree at the pull request head> [what else to look for]' >&2
  exit 2
fi
pr=$1
wt=$2
focus=${3:-}
out=${SHIFU_REVIEW_DIR:-${TMPDIR:-/tmp}/shifu-reviews}
mkdir -p "$out"
cd "$wt"
git fetch -q origin
head=$(gh pr view "$pr" --json headRefOid -q .headRefOid)
local_head=$(git rev-parse HEAD)
if [ "$head" != "$local_head" ]; then
  echo "worktree HEAD $local_head != PR head $head (just pushed? GitHub may lag: run again)" >&2
  exit 1
fi
gh pr view "$pr" --json title,body -q '.title + "\n\n" + .body' > "$out/pr-$pr-desc.txt"
git diff origin/main...HEAD > "$out/pr-$pr.diff"
review="$out/pr-$pr-$head.md"
codex exec -s read-only -C "$wt" -o "$review" "You are the independent reviewer of pull request #$pr in this repository (Shifu). You did not write it. Read AGENTS.md and CONTRIBUTING.md (sections 3 and 6). The description is in $out/pr-$pr-desc.txt and the full diff against main is in $out/pr-$pr.diff; the working tree is at the pull request's head commit $head, so read the surrounding code as needed. Look for correctness bugs, regressions against main, safety problems (this app runs on a person's own Mac beside their work: taking focus, input sent to the wrong window, leaking what is on screen, permission prompts, deleting or overwriting files it did not create, touching the Shifu that is running), missing tests, and mismatches between the code, the description and the docs. Apply the priority rules (CONTRIBUTING.md section 6 and AGENTS.md rule 4) to decide what blocks. Blocking: a bug that happens in normal use, a regression against main, a usable security hole, or a way to lose data, introduced or left unfixed by this change. Non-blocking (P3): a narrow timing race or hardening point found only by reading code, that nobody has seen happen, especially where this change already narrows the window compared with main. $focus Do not modify files. Write your review in Markdown: first line 'Review of head commit $head by Codex (codex exec, fresh session).', then findings, each marked blocking or non-blocking with file:line, then a last line that is exactly 'Verdict: ready to merge' or 'Verdict: changes requested'." < /dev/null > "$out/pr-$pr-$head.log" 2>&1
verdict=$(tail -n 1 "$review")
case "$verdict" in
  'Verdict: ready to merge' | 'Verdict: changes requested') ;;
  *)
    echo "the review does not end with a verdict line, so it was not posted: $review" >&2
    exit 1
    ;;
esac
gh pr review "$pr" --comment --body-file "$review" > /dev/null
echo "$verdict"
echo "posted: $review"
