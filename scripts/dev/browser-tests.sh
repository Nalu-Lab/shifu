#!/bin/sh
# Every real-browser test (web/test and the browser files of app/tests), run so that a full local run passes on a
# busy Mac where other sessions are testing too:
# - its own headless Chromium server (web/test/ci-connector.cjs, no window) on a port the system says is free,
#   never 9339, where another session's server may already be listening; stopped when the run ends;
# - the web tests run at most --jobs files at a time (default 2), not one per core;
# - the app's browser files run one at a time, as in CI: each starts Vite in app/, and Vite servers started together
#   there share one dependency cache and fail to load modules;
# - a failed app browser test is tried once more (--retry=1). Even one at a time, the fixtures configure Vite
#   differently, so the next server finds the shared dependency cache stale and builds it again while the page is
#   loading; on a busy Mac the page's import of /src/main.ts then fails ("Failed to fetch dynamically imported
#   module"). The second try meets a warm cache. A real failure fails both tries. CI does not retry.
# It always runs under scripts/dev/isolated-test.sh (AGENTS.md rule 5): started any other way, it starts itself again
# through it. It installs the npm packages of web/ and app/ there if they are missing. Both suites run even if the first fails; the exit status is non-zero if either did.
# Usage: scripts/dev/browser-tests.sh [--jobs N]
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
# Inside isolated-test.sh, HOME is the `user` folder of a shifu-iso.* folder whose `home` folder is SHIFU_HOME, and
# tmux's folder is a /tmp/shifu-tmux.* one. Anything else, a flag included, is not trusted: the run starts again
# through the wrapper.
isolated=
case ${HOME:-}:${TMUX_TMPDIR:-} in
  */shifu-iso.*/user:/tmp/shifu-tmux.*)
    if [ "${SHIFU_HOME:-}" = "${HOME%/user}/home" ]; then isolated=1; fi ;;
esac
if [ -z "$isolated" ]; then
  exec "$root/scripts/dev/isolated-test.sh" --allowlist "$root/scripts/dev/browser-tests.sh" "$@"
fi
jobs=2
while [ $# -gt 0 ]; do
  case $1 in
    --jobs) jobs=${2:-}; shift 2 || shift ;;
    --jobs=*) jobs=${1#--jobs=}; shift ;;
    *) jobs= ; break ;;
  esac
done
case $jobs in
  '' | *[!0-9]* | 0)
    echo 'usage: scripts/dev/browser-tests.sh [--jobs N]   (N >= 1)' >&2
    exit 2
    ;;
esac
# Nothing from the caller's shell may turn the headless browser into a visible or remote one, or make Playwright write
# a log over a file of the caller's (it empties DEBUG_FILE as soon as it is loaded). This comes before any npm or
# Playwright command. PWDEBUG=0 also overrides npm's pwdebug settings, which Playwright reads when PWDEBUG is unset.
unset DEBUG DEBUG_FILE SELENIUM_REMOTE_URL SELENIUM_REMOTE_CAPABILITIES SELENIUM_REMOTE_HEADERS \
  npm_config_pwdebug npm_package_config_pwdebug
PWDEBUG=0
export PWDEBUG
# Nothing starts while a folder these tools write in the repository is or holds a link (scripts/dev/check-links.sh).
"$root/scripts/dev/check-links.sh"
npm_ci=
# npm ci empties node_modules first, following it if it is a link: it runs only where there is no node_modules at all.
# One that is there but incomplete is left alone, for the person to look at.
install_packages() { # <folder> <package that must be there> [npm ci options...]
  dir=$1 need=$2
  shift 2
  if [ ! -e "$dir/node_modules" ] && [ ! -L "$dir/node_modules" ]; then
    (cd "$dir" && $npm_ci npm ci --no-audit --no-fund "$@")
  elif [ ! -d "$dir/node_modules/$need" ]; then
    echo "$dir/node_modules has no $need: run npm ci there yourself (nothing was installed or removed)" >&2
    exit 1
  fi
}
install_packages "$root/web" playwright-core --ignore-scripts
install_packages "$root/app" vitest
# Every cache goes to the isolated HOME, not to app/node_modules: the test servers' Vite cache (the fixtures read
# SHIFU_TEST_VITE_CACHE_DIR; unset, as in CI, Vite keeps its default) and Vitest's own (see the vitest flags below).
SHIFU_TEST_VITE_CACHE_DIR=$HOME/vite-cache
export SHIFU_TEST_VITE_CACHE_DIR
# Playwright looks for its browsers under the real home (isolated-test.sh keeps PLAYWRIGHT_BROWSERS_PATH pointing
# there); a missing one is downloaded once, headless only. That cache is shared with every other project on the Mac:
# PLAYWRIGHT_SKIP_BROWSER_GC keeps the install from deleting the browsers it does not know.
(cd "$root/web" && PLAYWRIGHT_SKIP_BROWSER_GC=1 npx --no-install playwright-core install chromium-headless-shell > /dev/null)

connector=$root/web/test/ci-connector.cjs
log=$(mktemp "$HOME/browser-server.XXXXXX")
exited='browser-tests.sh: the browser server exited; starting it again'
# The server is kept running for the whole run: if it stops (a crash, or a process that kills headless browsers it
# did not start), it is started again on the same port, so that only the tests in flight fail and their retry
# passes, and the end of the run says how often it happened.
supervise() {
  child=
  trap 'if [ -n "$child" ]; then kill "$child" 2> /dev/null || true; wait "$child" 2> /dev/null || true; fi; exit 0' TERM
  while :; do
    node "$connector" serve >> "$log" 2>&1 &
    child=$!
    wait "$child" || true
    child=
    echo "$exited" >> "$log"
    sleep 1
  done
}
server=
stop_server() {
  if [ -n "$server" ]; then
    kill "$server" 2> /dev/null || true
    wait "$server" 2> /dev/null || true
    server=
  fi
}
trap stop_server EXIT
trap 'exit 130' INT TERM
free_port() {
  node -e 'const s = require("net").createServer(); s.listen(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); });'
}
# The port is free when asked, but another process could take it before the server binds it: then the server keeps
# exiting, and the next attempt asks for a new port.
attempt=0
while [ -z "$server" ]; do
  attempt=$((attempt + 1))
  if [ "$attempt" -gt 5 ]; then
    echo "browser-tests.sh: the headless browser server did not start; its last log:" >&2
    cat "$log" >&2
    exit 1
  fi
  : > "$log"
  SHIFU_TEST_BROWSER_PORT=$(free_port)
  export SHIFU_TEST_BROWSER_PORT
  supervise &
  server=$!
  i=0
  while ! grep -q '^browser server ' "$log"; do
    i=$((i + 1))
    if [ "$(grep -c "^$exited" "$log" || true)" -ge 2 ] || [ "$i" -gt 300 ]; then
      stop_server
      break
    fi
    sleep 0.1
  done
done
export SHIFU_TEST_CONNECTOR="$connector"
echo "headless browser server on 127.0.0.1:$SHIFU_TEST_BROWSER_PORT"

status=0
echo "== web/test (at most $jobs files at a time)"
(cd "$root/web" && env -u SHIFU_UI_LANG node --test --test-concurrency="$jobs" test/*.test.mjs) || status=1
echo "== app/tests (one file at a time)"
(cd "$root/app" && npx --no-install vitest run --no-cache --no-fsModuleCache --configLoader native --no-file-parallelism --retry=1 tests/) || status=1
restarts=$(grep -c "^$exited" "$log" || true)
if [ "$restarts" -gt 0 ]; then
  echo "browser-tests.sh: the browser server stopped $restarts time(s) during the run and was started again" >&2
fi
if [ "$status" -ne 0 ] || [ "$restarts" -gt 0 ]; then
  echo '--- the browser server log (last 40 lines)' >&2
  tail -n 40 "$log" >&2
fi
exit $status
