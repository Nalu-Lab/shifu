#!/bin/sh
# The desktop scene files (app/tests/scene-parts.mjs) in headless WebKit, one file at a time, through isolated-test.sh.
# CI runs them in Chromium. The installed app draws its pages with WebKit, which differs in clicks, focus, text input
# and layout: a click it never sent (#552) passed in Chromium. So run the scenes your change touches here as well.
# Nothing opens on the screen, and nothing is installed or deleted: when npm's packages or Playwright's WebKit (about
# 300 MB) are missing, it says how to get them.
# Usage: scripts/dev/scenes.sh [scene file...]   e.g. scripts/dev/scenes.sh tests/team-bar.test.mjs
#        without a file: every one of them, about 17 minutes
set -eu
root=$(CDPATH= cd "$(dirname "$0")/../.." && pwd)
# Playwright takes these from the shell: the first opens a window in spite of `headless`, the second is a file it empties.
unset PWDEBUG DEBUG_FILE
for needed in app/node_modules/vitest web/node_modules/playwright-core; do
  if [ ! -d "$root/$needed" ]; then
    echo "run npm ci in $root/${needed%%/*} first" >&2
    exit 2
  fi
done
cd "$root/app"
if ! node -e 'require("fs").accessSync(require(process.argv[1]).webkit.executablePath())' "$root/web/node_modules/playwright-core" 2>/dev/null; then
  # --no-remove: other projects share that cache, and the installer would clear what it takes for unused in it.
  echo "Playwright's WebKit is missing. In $root/web, run: npx playwright-core install --no-remove webkit" >&2
  exit 2
fi
if [ $# -eq 0 ]; then
  # An assignment of its own, so that a failure ends the script: without a file, npm test would run every test there is.
  # scene-parts.mjs refuses a list that misses a scene file, and a name with a space.
  files=$(node tests/scene-parts.mjs all)
  set -- $files
fi
# One file at a time: they all start Vite in app/ and share its dependency cache.
exec "$root/scripts/dev/isolated-test.sh" env SHIFU_TEST_CONNECTOR="$root/web/test/webkit-connector.cjs" \
  npm test -- --no-file-parallelism "$@"
