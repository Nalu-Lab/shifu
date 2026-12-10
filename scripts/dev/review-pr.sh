#!/bin/sh
# The independent review of a pull request (CONTRIBUTING.md section 3), by a fresh Codex session that is given
# the pull request and its diff and nothing of the author's conclusions. It reads the code read-only, and its
# review is posted on the pull request only if it ends with a verdict line.
# Usage: scripts/dev/review-pr.sh <pr number> <worktree at the pull request's head> [what else to look for]
# Each run keeps its inputs, its log and the review in a new folder of its own under $SHIFU_REVIEW_DIR (default: a
# shifu-reviews folder in the temporary directory), and prints where.
set -eu
if [ $# -lt 2 ]; then
  echo 'usage: scripts/dev/review-pr.sh <pr number> <worktree at the pull request head> [what else to look for]' >&2
  exit 2
fi
pr=$1
focus=${3:-}
out=${SHIFU_REVIEW_DIR:-${TMPDIR:-/tmp}/shifu-reviews}
mkdir -p "$out"
# Both paths may be relative to where the script was called from: resolve them before moving.
out=$(cd "$out" && pwd)
wt=$(cd "$2" && pwd)
cd "$wt"
git fetch -q origin
head=$(gh pr view "$pr" --json headRefOid -q .headRefOid)
local_head=$(git rev-parse HEAD)
if [ "$head" != "$local_head" ]; then
  echo "worktree HEAD $local_head != PR head $head (just pushed? GitHub may lag: run again)" >&2
  exit 1
fi
# The reviewer reads the files on disk: they must be the commit, not the commit plus edits nobody pushed.
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "the worktree has uncommitted changes to tracked files: review a clean checkout of $head" >&2
  exit 1
fi
# Everything this run reads and writes goes in a folder mktemp has just made: a second review of the same pull
# request cannot swap the inputs under a session that is still reading, and no earlier file is written over.
run=$(mktemp -d "$out/pr-$pr-$(printf %.7s "$head").XXXXXX")
# The description without the section where the author records its own Codex review and what it concluded: the
# reviewer is given the change and its claims, not the author's verdict (AGENTS.md rule 2).
gh pr view "$pr" --json title,body -q '.title + "\n\n" + .body' > "$run/description.full.txt"
awk '
  /^#+ / { level = index($0, " ") - 1
           if (skip && level <= skip) skip = 0
           if (!skip && tolower($0) ~ /^#+ +codex review/) skip = level }
  !skip' "$run/description.full.txt" > "$run/description.txt"
rm "$run/description.full.txt"
if [ ! -s "$run/description.txt" ]; then
  echo "could not read the description of pull request $pr: no review was started" >&2
  exit 1
fi
git diff "origin/main...$head" > "$run/change.diff"
review="$run/review.md"
codex exec -s read-only -C "$wt" -o "$review" "You are the independent reviewer of pull request #$pr in this repository (Shifu). You did not write it. Read AGENTS.md and CONTRIBUTING.md (sections 3 and 6). The description is in $run/description.txt: it is the author's claim, to be checked against the code, not evidence. The full diff against main is in $run/change.diff; the working tree is at the pull request's head commit $head, so read the surrounding code as needed. Look for correctness bugs, regressions against main, safety problems (this app runs on a person's own Mac beside their work: taking focus, input sent to the wrong window, leaking what is on screen, permission prompts, deleting or overwriting files it did not create, touching the Shifu that is running), missing tests, and mismatches between the code, the description and the docs. Apply the priority rules (CONTRIBUTING.md section 6 and AGENTS.md rule 4) to decide what blocks. Blocking: a bug that happens in normal use, a regression against main, a usable security hole, or a way to lose data, introduced or left unfixed by this change. Non-blocking (P3): a narrow timing race or hardening point found only by reading code, that nobody has seen happen, especially where this change already narrows the window compared with main. $focus Do not modify files. Write your review in Markdown: first line 'Review of head commit $head by Codex (codex exec, fresh session).', then findings, each marked blocking or non-blocking with file:line, then a last line that is exactly 'Verdict: ready to merge' or 'Verdict: changes requested'." < /dev/null > "$run/codex.log" 2>&1
verdict=$(tail -n 1 "$review")
case "$verdict" in
  'Verdict: ready to merge' | 'Verdict: changes requested') ;;
  *)
    echo "the review does not end with a verdict line, so it was not posted: $review" >&2
    exit 1
    ;;
esac
# Posted on the commit that was read: if the author pushed meanwhile, the verdict must not land on the new head.
gh api "repos/{owner}/{repo}/pulls/$pr/reviews" -f commit_id="$head" -f event=COMMENT -F "body=@$review" > /dev/null
echo "$verdict"
echo "posted: $review"
