#!/bin/sh
# Everything a pull request is checked with, run locally in one command, each step away from the running Shifu
# (scripts/dev/isolated-test.sh):
#   1. clippy, with the toolchain CI pins, on the CLI crate and the desktop app's crate (scripts/dev/clippy.sh --app);
#   2. cargo test;
#   3. the remote crypto module the frontend tests import, built if missing or stale (scripts/dev/remote-crypto.sh);
#   4. the frontend unit tests and build (npm test and npm run build in app/);
#   5. the Python suites of CI's supervision job;
#   6. every real-browser test (scripts/dev/browser-tests.sh: a private headless browser, capped parallelism).
# It stops at the first step that fails. Options: --jobs N is passed to step 6; --no-browser skips step 6.
# Not here: CI's macOS-only job runs the same cargo test, and Swift's tests (`swift test --package-path
# native/computer-use-macos`) are run by hand when Swift changed.
# Usage: scripts/dev/check-all.sh [--jobs N] [--no-browser]
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
iso=$root/scripts/dev/isolated-test.sh
browser=1
jobs=2
while [ $# -gt 0 ]; do
  case $1 in
    --no-browser) browser= ; shift ;;
    --jobs) jobs=${2:-}; shift 2 || shift ;;
    --jobs=*) jobs=${1#--jobs=}; shift ;;
    *)
      echo 'usage: scripts/dev/check-all.sh [--jobs N] [--no-browser]' >&2
      exit 2
      ;;
  esac
done
step() {
  echo
  echo "== $1"
}
step 'clippy (CLI and app crates)'
"$iso" "$root/scripts/dev/clippy.sh" --app
step 'cargo test'
(cd "$root" && "$iso" cargo test --locked)
step 'remote crypto module'
"$iso" "$root/scripts/dev/remote-crypto.sh"
step 'frontend unit tests and build (app/)'
[ -d "$root/app/node_modules/vitest" ] || (cd "$root/app" && "$iso" npm ci --no-audit --no-fund)
(cd "$root/app" && "$iso" npm test && "$iso" npm run build)
step 'Python suites'
for suite in tests/test_autopilot.py scripts/release/test_update_manifest.py scripts/release/test_relink_docs.py \
  scripts/test_encode_portraits.py scripts/dev/test_dev_scripts.py; do
  (cd "$root" && "$iso" python3 "$suite")
done
if [ -n "$browser" ]; then
  step 'browser tests'
  "$root/scripts/dev/browser-tests.sh" --jobs "$jobs"
fi
echo
echo 'check-all: everything passed'
