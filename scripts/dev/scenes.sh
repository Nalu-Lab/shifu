#!/bin/sh
# The desktop scene files (app/tests/scene-parts.mjs) in headless WebKit, one file at a time, through isolated-test.sh.
# CI runs them in Chromium. The installed app draws its pages with WebKit, which differs in clicks, focus, text input
# and layout: a click it never sent (#552) passed in Chromium. So run the scenes your change touches here as well.
# Nothing opens on the screen. Needs `npm ci` in app/ and web/ once. The first run downloads WebKit into Playwright's
# own cache (about 300 MB there); later runs find it.
# Usage: scripts/dev/scenes.sh [scene file...]   e.g. scripts/dev/scenes.sh tests/team-bar.test.mjs
#        without a file: every one of them, about 17 minutes
set -eu
root=$(CDPATH= cd "$(dirname "$0")/../.." && pwd)
for needed in app web; do
  if [ ! -d "$root/$needed/node_modules" ]; then
    echo "run npm ci in $root/$needed first" >&2
    exit 2
  fi
done
(cd "$root/web" && npx playwright-core install webkit)
cd "$root/app"
if [ $# -eq 0 ]; then
  # The names hold no spaces: scene-parts.mjs refuses such a file.
  set -- $(node -e 'import("./tests/scene-parts.mjs").then((m) => console.log(m.parts.flatMap((p) => Object.keys(p)).join(" ")))')
fi
# One file at a time: they all start Vite in app/ and share its dependency cache.
exec "$root/scripts/dev/isolated-test.sh" env SHIFU_TEST_CONNECTOR="$root/web/test/webkit-connector.cjs" \
  npm test -- --no-file-parallelism "$@"
