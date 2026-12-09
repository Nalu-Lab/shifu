#!/bin/sh
# Run a command away from the Shifu that is running on this machine (AGENTS.md rule 5), and away from the person's
# own files:
# - the live session's variables are removed;
# - HOME is a temporary folder, because parts of Shifu find their place from HOME alone (the Node runtime is
#   `~/.shifu/runtime` whatever SHIFU_HOME says). The toolchains that live in the real home are named explicitly
#   so that they keep working: CARGO_HOME, RUSTUP_HOME, npm's cache and Playwright's browsers;
# - every folder Shifu keeps state in (the CLI's, the app's, computer use's, the browser's and the relay's homes,
#   and the folder the relay's launch entry goes in) is in that temporary folder too;
# - TMUX_TMPDIR points at a second one, so that tmux's default socket folder (where the running Shifu's `shifu`
#   socket lives) is out of reach.
# Both folders are deleted when the command ends. Left alone on purpose: the overrides that only name a runtime to
# use (SHIFU_BROWSER_RUNTIME and the like), so that a caller can still point a run at one.
# This covers what the tests build (debug builds). A packaged release binary ignores the test override of computer
# use's switch and record and finds them from the account's home whatever HOME says: with one of those, run only
# commands that change nothing (`shifu version`, `shifu help`), and never `shifu computer`.
# Usage: scripts/dev/isolated-test.sh <command...>     e.g. scripts/dev/isolated-test.sh cargo test
if [ $# -eq 0 ]; then
  echo 'usage: scripts/dev/isolated-test.sh <command...>' >&2
  exit 2
fi
t=$(mktemp -d "${TMPDIR:-/tmp}/shifu-iso.XXXXXX") || exit 1
# A socket path has about 100 characters to live in, and macOS's own temporary folder uses half of them: the tmux
# folder gets a short path of its own.
s=$(mktemp -d /tmp/shifu-tmux.XXXXXX) || { rmdir "$t"; exit 1; }
# Only the two folders mktemp just made are ever removed.
trap 'rm -rf "$t" "$s"' EXIT
trap 'exit 130' INT TERM
if [ -n "${HOME:-}" ]; then
  : "${CARGO_HOME:=$HOME/.cargo}" "${RUSTUP_HOME:=$HOME/.rustup}" "${npm_config_cache:=$HOME/.npm}"
  : "${PLAYWRIGHT_BROWSERS_PATH:=$HOME/Library/Caches/ms-playwright}"
  export CARGO_HOME RUSTUP_HOME npm_config_cache PLAYWRIGHT_BROWSERS_PATH
fi
mkdir "$t/user" || exit 1
env -u SHIFU_SOCKET -u SHIFU_APP_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID -u SHIFU_COMPUTER_TOKEN \
  -u SHIFU_REMOTE_LAUNCH_LABEL HOME="$t/user" \
  SHIFU_HOME="$t/home" SHIFU_APP_HOME="$t/app" SHIFU_COMPUTER_HOME="$t/computer" \
  SHIFU_COMPUTER_TEST_FIXED_HOME="$t/home/computer-fixed" SHIFU_BROWSER_HOME="$t/browser" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launch" TMUX_TMPDIR="$s" "$@"
