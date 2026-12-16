#!/bin/sh
# Run a command away from the Shifu that is running on this machine (AGENTS.md rule 5), and away from the person's
# own files:
# - no SHIFU_* variable is inherited: not the live session's (SHIFU_SOCKET, SHIFU_ID, ...), and not an override
#   left in the shell that could point at a real folder. Nor are TMUX and TMUX_PANE, the variables that move an
#   agent CLI's own folder (CODEX_HOME, KIMI_CODE_HOME, CLAUDE_CONFIG_DIR, XDG_*), the API keys the code reads, or
#   DEBUG and DEBUG_FILE (Playwright opens DEBUG_FILE for writing, emptying it, as soon as it is loaded);
# - HOME is a temporary folder, because parts of Shifu and every agent CLI find their place from HOME alone (the
#   Node runtime is `~/.shifu/runtime` whatever SHIFU_HOME says). The toolchains that live in the real home are
#   named explicitly so that they keep working: CARGO_HOME, RUSTUP_HOME, npm's cache and Playwright's browsers;
# - every folder Shifu keeps state in (the CLI's, the app's, computer use's, the browser's and the relay's homes,
#   and the folder the relay's launch entry goes in) is in that temporary folder too;
# - TMUX_TMPDIR points at a second one, so that tmux's default socket folder (where the running Shifu's `shifu`
#   socket lives) is out of reach.
# Both folders are deleted when the command ends.
# To give the command a SHIFU_* variable of your own, put it in the command:
#   scripts/dev/isolated-test.sh env SHIFU_BROWSER_RUNTIME=/path/to/runtime cargo test
# This covers what the tests build (debug builds). A packaged release binary ignores the test override of computer
# use's switch and record and finds them from the account's home whatever HOME says: with one of those, run only
# commands that change nothing (`shifu version`, `shifu help`), and never `shifu computer`.
# With --allowlist first, the command gets only an allowed set of variables, not the rest of the caller's: PATH,
# LANG and LC_*, TERM, TMPDIR, USER, LOGNAME, SHELL, the toolchains' CARGO_HOME, RUSTUP_HOME, RUSTUP_TOOLCHAIN,
# CARGO_TARGET_DIR, npm_config_cache and PLAYWRIGHT_BROWSERS_PATH, and the ones set below. Nothing else a shell
# may carry (DEBUG_FILE, PWDEBUG, TAURI_*, npm_config_*, ...) reaches the tools. The local runners (check-all.sh,
# browser-tests.sh, clippy.sh --app) use it; without the flag the behaviour is unchanged, so that a builder's own
# settings (RUST_BACKTRACE, ...) still reach `scripts/dev/isolated-test.sh cargo test`.
# Usage: scripts/dev/isolated-test.sh [--allowlist] <command...>     e.g. scripts/dev/isolated-test.sh cargo test
allowlist=
if [ "${1:-}" = --allowlist ]; then
  allowlist=1
  shift
fi
if [ $# -eq 0 ]; then
  echo 'usage: scripts/dev/isolated-test.sh [--allowlist] <command...>' >&2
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
# The names are read from awk's own table of the environment, in the C locale, so that no value (several lines, or
# bytes that are not text) can hide a name or stop the listing; each matches an identifier pattern, so it is safe
# to hand to unset. If the listing fails, nothing is run.
if [ -n "$allowlist" ]; then
  pattern='^[A-Za-z_][A-Za-z0-9_]*$'
else
  pattern='^SHIFU_[A-Za-z0-9_]+$'
fi
names=$(LC_ALL=C awk -v p="$pattern" 'BEGIN { for (k in ENVIRON) if (k ~ p) print k }') || {
  echo 'isolated-test.sh: could not list the environment; nothing was run' >&2
  exit 1
}
for v in $names; do
  if [ -n "$allowlist" ]; then
    case $v in
      PATH | LANG | LC_* | TERM | TMPDIR | USER | LOGNAME | SHELL | CARGO_HOME | RUSTUP_HOME | RUSTUP_TOOLCHAIN | \
        CARGO_TARGET_DIR | npm_config_cache | PLAYWRIGHT_BROWSERS_PATH) continue ;;
    esac
  fi
  unset "$v" 2> /dev/null || true
done
unset TMUX TMUX_PANE CODEX_HOME KIMI_CODE_HOME KIMI_CODE_BASE_URL CLAUDE_CONFIG_DIR \
  XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME DASHSCOPE_API_KEY STEP_API_KEY DEBUG DEBUG_FILE
mkdir "$t/user" || exit 1
env HOME="$t/user" SHIFU_HOME="$t/home" SHIFU_APP_HOME="$t/app" SHIFU_COMPUTER_HOME="$t/computer" \
  SHIFU_COMPUTER_TEST_FIXED_HOME="$t/home/computer-fixed" SHIFU_BROWSER_HOME="$t/browser" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launch" TMUX_TMPDIR="$s" "$@"
