#!/bin/sh
# Run a command away from the Shifu that is running on this machine (AGENTS.md rule 5), and away from the person's
# own files:
# - no SHIFU_* variable is inherited: not the live session's (SHIFU_SOCKET, SHIFU_ID, ...), and not an override
#   left in the shell that could point at a real folder. Nor are TMUX and TMUX_PANE, the variables that move an
#   agent CLI's own folder (CODEX_HOME, KIMI_CODE_HOME, CLAUDE_CONFIG_DIR, XDG_*), or the API keys the code reads;
# - HOME is a temporary folder, because parts of Shifu and every agent CLI find their place from HOME alone (the
#   Node runtime is `~/.shifu/runtime` whatever SHIFU_HOME says). The toolchains that live in the real home are
#   named explicitly so that they keep working: CARGO_HOME, RUSTUP_HOME, npm's cache and Playwright's browsers;
# - every folder Shifu keeps state in (the CLI's, the app's, computer use's, the browser's and the relay's homes,
#   and the folder the relay's launch entry goes in) is in that temporary folder too;
# - TMUX_TMPDIR points at a second one, so that tmux's default socket folder (where the running Shifu's `shifu`
#   socket lives) is out of reach.
# Both folders are deleted when the command ends (or is interrupted), and any tmux server the command left running
# in the private tmux folder is stopped.
# To give the command a SHIFU_* variable of your own, put it in the command:
#   scripts/dev/isolated-test.sh env SHIFU_BROWSER_RUNTIME=/path/to/runtime cargo test
# This covers what the tests build (debug builds). A packaged release binary ignores the test override of computer
# use's switch and record and finds them from the account's home whatever HOME says: with one of those, run only
# commands that change nothing (`shifu version`, `shifu help`), and never `shifu computer`.
# Usage: scripts/dev/isolated-test.sh <command...>     e.g. scripts/dev/isolated-test.sh cargo test
if [ $# -eq 0 ]; then
  echo 'usage: scripts/dev/isolated-test.sh <command...>' >&2
  exit 2
fi

# A bare cargo test/check used to leave a second target in every checkout, outside the cache budget.
# Only route Shifu's own standard checks. Keep explicit build locations and other commands as given.
check_component() {
  case "$1" in
    cargo) case "${2-}" in test|check|clippy) ;; *) return 1 ;; esac ;;
    scripts/dev/clippy.sh|./scripts/dev/clippy.sh) ;;
    *) return 1 ;;
  esac
  [ -z "${CARGO_TARGET_DIR+x}${CARGO_BUILD_TARGET_DIR+x}${CARGO_BUILD_BUILD_DIR+x}" ] || return 1
  root=$(CDPATH= cd -P "$(dirname "$0")/../.." && pwd) || return 1
  [ -e "$root/.git" ] && [ "$(git rev-parse --show-toplevel 2>/dev/null)" = "$root" ] || return 1
  # Cargo merges files from the working directory's ancestors and CARGO_HOME. Leave that
  # precedence (including included files and nonstandard output paths) to Cargo itself.
  config_dir=${CARGO_HOME:-$HOME/.cargo}
  [ ! -f "$config_dir/config" ] && [ ! -f "$config_dir/config.toml" ] || return 1
  dir=$(pwd -P) || return 1
  while :; do
    [ ! -f "$dir/.cargo/config" ] && [ ! -f "$dir/.cargo/config.toml" ] || return 1
    [ -n "$dir" ] || break
    dir=${dir%/*}
  done
  manifest=Cargo.toml
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --) break ;;
      --target-dir|--target-dir=*|--config|--config=*) return 1 ;;
      --manifest-path) shift; manifest=${1-} ;;
      --manifest-path=*) manifest=${1#*=} ;;
    esac
    shift || return 1
  done
  [ "${manifest##*/}" = Cargo.toml ] && [ -f "$manifest" ] || return 1
  folder=$(CDPATH= cd -P "$(dirname "$manifest")" && pwd) || return 1
  case "$folder" in
    "$root") echo cli ;;
    "$root/app/src-tauri") echo desktop ;;
    "$root/remote") echo remote ;;
    *) return 1 ;;
  esac
}

# Run isolation *inside* the cache lock: the second invocation sees CARGO_TARGET_DIR, and strips
# the manager's SHIFU_* variables along with the original ones before starting the test.
if component=$(check_component "$@"); then
  : "${CARGO_PROFILE_DEV_DEBUG:=line-tables-only}" "${CARGO_PROFILE_DEV_INCREMENTAL:=false}"
  export CARGO_PROFILE_DEV_DEBUG CARGO_PROFILE_DEV_INCREMENTAL
  exec python3 "$(dirname "$0")/../build-cache.py" run --kind "$component" --timeout-seconds 3600 -- /bin/sh "$0" "$@"
fi

t=$(mktemp -d "${TMPDIR:-/tmp}/shifu-iso.XXXXXX") || exit 1
# A socket path has about 100 characters to live in, and macOS's own temporary folder uses half of them: the tmux
# folder gets a short path of its own.
s=$(mktemp -d /tmp/shifu-tmux.XXXXXX) || { rmdir "$t"; exit 1; }
# On the way out: tmux servers the command left running on a socket in the private tmux folder are stopped (a
# server outlives its deleted socket), then the two folders mktemp just made are removed, and nothing else. A folder
# a test left without access is given its owner's access back first, or rm would leave it behind; files keep their
# modes (one could be a second name, a hard link, of a file outside).
# Only a socket file that is itself in the private folder, at any depth, is used: find does not follow links, and a
# socket with a second name (a hard link) is skipped, so that no link can lead the clean-up to another tmux server,
# the running Shifu's included; find hands each path over whole. A server answers only a tmux of its own version, so
# each tmux that Shifu itself would pick (Homebrew's, /usr/local's, then the one on PATH) is tried in turn. The
# private folder's own folders are opened first, so that a socket in one left without access is found too.
tmux_bins="/opt/homebrew/bin/tmux /usr/local/bin/tmux $(command -v tmux 2>/dev/null)"
cleanup() {
  find "$s" -type d -exec chmod u+rwx {} \; 2>/dev/null
  find "$s" -mindepth 1 -type s -links 1 -exec sh -c '
    bins=$1
    shift
    for sock do
      for bin in $bins; do
        [ -x "$bin" ] && env -u TMUX -u TMUX_PANE "$bin" -S "$sock" kill-server >/dev/null 2>&1 && break
      done
    done' sh "$tmux_bins" {} + 2>/dev/null
  rm -rf "$t" "$s" 2>/dev/null || {
    find "$t" "$s" -type d -exec chmod u+rwx {} \; 2>/dev/null
    rm -rf "$t" "$s"
  }
}
trap cleanup EXIT
trap 'exit 130' INT TERM
trap 'exit 129' HUP
if [ -n "${HOME:-}" ]; then
  : "${CARGO_HOME:=$HOME/.cargo}" "${RUSTUP_HOME:=$HOME/.rustup}" "${npm_config_cache:=$HOME/.npm}"
  : "${PLAYWRIGHT_BROWSERS_PATH:=$HOME/Library/Caches/ms-playwright}"
  export CARGO_HOME RUSTUP_HOME npm_config_cache PLAYWRIGHT_BROWSERS_PATH
fi
# The names are read from awk's own table of the environment, in the C locale, so that no value (several lines, or
# bytes that are not text) can hide a name or stop the listing; each matches an identifier pattern, so it is safe
# to hand to unset. If the listing fails, nothing is run.
names=$(LC_ALL=C awk 'BEGIN { for (k in ENVIRON) if (k ~ /^SHIFU_[A-Za-z0-9_]+$/) print k }') || {
  echo 'isolated-test.sh: could not list the environment; nothing was run' >&2
  exit 1
}
for v in $names; do
  unset "$v"
done
unset TMUX TMUX_PANE CODEX_HOME KIMI_CODE_HOME KIMI_CODE_BASE_URL CLAUDE_CONFIG_DIR \
  XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME DASHSCOPE_API_KEY STEP_API_KEY
mkdir "$t/user" || exit 1
env HOME="$t/user" SHIFU_HOME="$t/home" SHIFU_APP_HOME="$t/app" SHIFU_COMPUTER_HOME="$t/computer" \
  SHIFU_COMPUTER_TEST_FIXED_HOME="$t/home/computer-fixed" SHIFU_BROWSER_HOME="$t/browser" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launch" TMUX_TMPDIR="$s" "$@"
