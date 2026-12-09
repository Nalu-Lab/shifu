#!/bin/sh
# Run a command away from the Shifu that is running on this machine (AGENTS.md rule 5): the live session's
# variables are removed, and SHIFU_HOME and SHIFU_COMPUTER_HOME point into a temporary folder that is deleted
# when the command ends. Tests that need tmux still start their own private socket.
# Usage: scripts/dev/isolated-test.sh <command...>     e.g. scripts/dev/isolated-test.sh cargo test
if [ $# -eq 0 ]; then
  echo 'usage: scripts/dev/isolated-test.sh <command...>' >&2
  exit 2
fi
t=$(mktemp -d "${TMPDIR:-/tmp}/shifu-iso.XXXXXX") || exit 1
# Only the folder mktemp just made is ever removed.
trap 'rm -rf "$t"' EXIT
trap 'exit 130' INT TERM
env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID -u SHIFU_COMPUTER_TOKEN \
  SHIFU_HOME="$t/home" SHIFU_COMPUTER_HOME="$t/computer" "$@"
