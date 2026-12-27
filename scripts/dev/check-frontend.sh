#!/bin/bash
# Check a committed desktop frontend once, without installing dependencies in the checkout.
# Usage: scripts/dev/check-frontend.sh [path/to/wasm-bindgen]
set -euo pipefail
# A directory search path could redirect npm ci into a different project's app directory.
unset CDPATH
if (( $# > 1 )); then
  echo 'usage: scripts/dev/check-frontend.sh [path/to/wasm-bindgen]' >&2
  exit 2
fi
root=$(cd "$(dirname "$0")/../.." && pwd)
bindgen=${1:-"$root/target/remote-tools/bin/wasm-bindgen"}
if (( $# == 0 )) && [[ ! -x "$bindgen" ]]; then
  bindgen=$(command -v wasm-bindgen || true)
fi
if [[ ! -f "$bindgen" || ! -x "$bindgen" ]]; then
  echo 'Pass the wasm-bindgen executable matching scripts/build-remote-crypto.sh or put it on PATH.' >&2
  exit 2
fi
[[ "$bindgen" == /* ]] || bindgen="$PWD/$bindgen"
cd "$root"
# A Git hook may have exported the caller's repository or index. Use this checkout throughout.
local_vars=$(git rev-parse --local-env-vars)
while IFS= read -r name; do unset "$name"; done <<< "$local_vars"
commit=$(git rev-parse --verify HEAD)
changes=$(git status --porcelain --untracked-files=normal)
if [[ -n "$changes" ]]; then
  echo 'This checks a clean commit. Test uncommitted changes directly in the worktree.' >&2
  exit 1
fi
echo "Checking the desktop frontend at $commit"
# The wrapper owns the snapshot, including any output left by a failed command. Give the
# module builder a private copy of its tool so it never installs anything in the caller's tree.
exec scripts/dev/isolated-test.sh /bin/bash -euo pipefail -c '
  mkdir "$HOME/snapshot"
  git archive "$1" | tar -x -C "$HOME/snapshot"
  cd "$HOME/snapshot"
  mkdir -p target/remote-tools/bin
  cp "$2" target/remote-tools/bin/wasm-bindgen
  unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_BUILD_DIR
  bash scripts/build-remote-crypto.sh
  cd "$HOME/snapshot/app"
  npm ci --include=dev --prefer-offline --no-audit --no-fund
  npm test -- --maxWorkers=2
  npm run build
  test -s dist/index.html
' frontend "$commit" "$bindgen"
