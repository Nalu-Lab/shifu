#!/bin/zsh
# Build the shifu CLI, the relay and the desktop app under several release-profile variants (Cargo's
# CARGO_PROFILE_RELEASE_* overrides, nothing committed) and record each binary's size and clean build time
# (docs/design/performance.md, 2.1). Every build gets a new empty target dir from `mktemp -d` (removed again
# afterwards, and on exit), so the time includes all dependencies and build scripts; the crates' sources come from
# ~/.cargo's cache. Two runs never share a folder. Slow.
# Times are wall-clock: run it on an otherwise idle machine if the times matter.
#   scripts/perf/release-matrix.sh [variants] [crates] [out dir]
# The out dir must not exist yet (it is created); without one, a new folder under target/ is made.
#   e.g. scripts/perf/release-matrix.sh "base safe" "cli remote"
# The app needs the frontend built first: scripts/build-remote-crypto.sh, then npm --prefix app run build.
# Results: <out dir>/matrix.tsv (crate, variant, bytes or FAIL, seconds) and the binaries; it ends with DONE, or with
# FAILED and a non-zero exit when any build failed.
set -u
W=$(cd "$(dirname "$0")/../.." && pwd)
if [ -n "${3:-}" ]; then
  OUT=$3
  [ -e "$OUT" ] && { echo "out dir already exists, give a new one: $OUT" >&2; exit 2; }
  mkdir -p "$OUT"
else
  mkdir -p "$W/target"
  OUT=$(mktemp -d "$W/target/perf-matrix.XXXXXX")
fi
echo "results: $OUT" >&2
td=""
failed=()
cleanup() { if [ -n "$td" ]; then rm -rf "$td"; td=""; fi }
trap cleanup EXIT
trap 'cleanup; exit 130' INT TERM
LOG=$OUT/matrix.tsv
typeset -A V
V[base]=""
V[lto-thin]="CARGO_PROFILE_RELEASE_LTO=thin"
V[lto-fat]="CARGO_PROFILE_RELEASE_LTO=fat"
V[cgu1]="CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
V[opt-s]="CARGO_PROFILE_RELEASE_OPT_LEVEL=s"
V[opt-z]="CARGO_PROFILE_RELEASE_OPT_LEVEL=z"
V[abort]="CARGO_PROFILE_RELEASE_PANIC=abort"
V[strip]="CARGO_PROFILE_RELEASE_STRIP=symbols"
V[safe]="CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
V[safe-s]="CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_OPT_LEVEL=s"
V[all]="CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort"
ORDER=(${=1:-base strip lto-thin lto-fat cgu1 opt-s opt-z abort safe safe-s all})
CRATES=(${=2:-cli remote app})
for c in $CRATES; do
  case $c in
    cli) args=(--manifest-path $W/Cargo.toml --bin shifu); bin=shifu ;;
    remote) args=(--manifest-path $W/remote/Cargo.toml --bin shifu-remote); bin=shifu-remote ;;
    app) args=(--manifest-path $W/app/src-tauri/Cargo.toml --features tauri/custom-protocol); bin=shifu-app ;;
    *) echo "unknown crate: $c (cli, remote or app)" >&2; exit 2 ;;
  esac
  for v in $ORDER; do
    (( ${+V[$v]} )) || { echo "unknown variant: $v" >&2; exit 2; }
    td=$(mktemp -d "${TMPDIR:-/tmp}/shifu-perf-build.XXXXXX")
    s=$(date +%s)
    env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID ${=V[$v]} CARGO_TARGET_DIR=$td cargo build --locked --release $args > $OUT/$c-$v.log 2>&1
    rc=$?
    e=$(( $(date +%s) - s ))
    # A row counts only with a binary copied and sized; a failed build, copy or size is a failed row.
    sz=""
    if [ $rc -eq 0 ] && cp "$td/release/$bin" "$OUT/$c-$v"; then sz=$(stat -f %z "$OUT/$c-$v" 2>/dev/null || true); fi
    if [[ ! $sz =~ ^[0-9]+$ ]]; then sz=FAIL; failed+=("$c-$v"); fi
    printf '%s\t%s\t%s\t%s\n' $c $v $sz $e >> $LOG
    rm -rf "$td"; td=""
  done
done
# The other variants are still built after a failure; the exit status says whether the matrix is complete.
if (( ${#failed} )); then
  echo "FAILED: ${failed[*]} (logs in $OUT)" | tee -a $LOG >&2
  exit 1
fi
echo DONE >> $LOG
