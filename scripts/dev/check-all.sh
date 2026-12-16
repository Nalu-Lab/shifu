#!/bin/sh
# Everything a pull request is checked with, run locally in one command, each step away from the running Shifu
# (scripts/dev/isolated-test.sh). First, scripts/dev/check-links.sh: nothing starts while a folder these tools write
# in the repository is or holds a link. Then:
#   1. clippy, with the toolchain CI pins, on the CLI crate and the desktop app's crate (scripts/dev/clippy.sh --app);
#   2. cargo test;
#   3. the remote crypto module the frontend tests import, built if missing or stale (scripts/dev/remote-crypto.sh);
#   4. the frontend unit tests and build (npm test in app/, then its build: `tsc --noEmit` and `vite build` into a new
#      folder of the isolated HOME, never app/dist, which vite would empty first);
#   5. the Python suites of CI's supervision job;
#   6. every real-browser test (scripts/dev/browser-tests.sh: a private headless browser, capped parallelism).
# It stops at the first step that fails. Options: --jobs N is passed to step 6; --no-browser skips step 6.
# Not here: CI's macOS-only job runs the same cargo test, and Swift's tests (`swift test --package-path
# native/computer-use-macos`) are run by hand when Swift changed.
# Usage: scripts/dev/check-all.sh [--jobs N] [--no-browser]
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
iso=$root/scripts/dev/isolated-test.sh
# Each step gets only the allowed variables (isolated-test.sh --allowlist), none of the caller's others.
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
# Nothing starts while a folder these tools write in the repository is or holds a link (scripts/dev/check-links.sh).
"$root/scripts/dev/check-links.sh"
step() {
  echo
  echo "== $1"
}
step 'clippy (CLI and app crates)'
"$iso" --allowlist "$root/scripts/dev/clippy.sh" --app
step 'cargo test'
(cd "$root" && "$iso" --allowlist cargo test --locked)
step 'remote crypto module'
"$iso" --allowlist "$root/scripts/dev/remote-crypto.sh"
step 'frontend unit tests and build (app/)'
# npm ci empties node_modules first, following it if it is a link: it runs only where there is no node_modules at all.
# One that is there but incomplete is left alone, for the person to look at.
install_packages() { # <folder> <package that must be there> [npm ci options...]
  dir=$1 need=$2
  shift 2
  if [ ! -e "$dir/node_modules" ] && [ ! -L "$dir/node_modules" ]; then
    (cd "$dir" && "$iso" --allowlist npm ci --no-audit --no-fund "$@")
  elif [ ! -d "$dir/node_modules/$need" ]; then
    echo "$dir/node_modules has no $need: run npm ci there yourself (nothing was installed or removed)" >&2
    exit 1
  fi
}
install_packages "$root/app" vitest
# Vitest keeps no cache (results, transformed modules) and loads vite.config.ts without writing a bundled copy into
# app/node_modules/.vite-temp; the build loads it the same way and writes into the isolated HOME.
(cd "$root/app" && "$iso" --allowlist npm test -- --no-cache --no-fsModuleCache --configLoader native)
(cd "$root/app" && "$iso" --allowlist sh -c 'npx --no-install tsc --noEmit && npx --no-install vite build --configLoader native --outDir "$HOME/dist" --emptyOutDir')
step 'Python suites'
for suite in tests/test_autopilot.py scripts/release/test_update_manifest.py scripts/release/test_relink_docs.py \
  scripts/test_encode_portraits.py scripts/dev/test_dev_scripts.py scripts/dev/test_smoke_agent_files.py; do
  (cd "$root" && "$iso" --allowlist python3 "$suite")
done
if [ -n "$browser" ]; then
  step 'browser tests'
  "$root/scripts/dev/browser-tests.sh" --jobs "$jobs"
fi
echo
echo 'check-all: everything passed'
