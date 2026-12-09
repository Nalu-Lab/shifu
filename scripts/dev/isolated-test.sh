#!/bin/sh
# Run a command away from the Shifu that is running on this machine (AGENTS.md rule 5): the live session's
# variables are removed; every folder Shifu keeps state in (the CLI's, the app's, computer use's, the browser's and
# the relay's homes, and the folder the relay's launch entry goes in) points into a temporary folder; and
# TMUX_TMPDIR points at another, so that tmux's default socket folder (where the running Shifu's `shifu` socket
# lives) is out of reach. Both folders are deleted when the command ends.
# Left alone on purpose: HOME (cargo and npm live there) and the overrides that only name a runtime to use
# (SHIFU_BROWSER_RUNTIME and the like), so that a caller can still point a run at one.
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
env -u SHIFU_SOCKET -u SHIFU_APP_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID -u SHIFU_COMPUTER_TOKEN \
  SHIFU_HOME="$t/home" SHIFU_APP_HOME="$t/app" SHIFU_COMPUTER_HOME="$t/computer" SHIFU_BROWSER_HOME="$t/browser" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launch" TMUX_TMPDIR="$s" "$@"
