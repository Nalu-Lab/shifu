#!/bin/zsh
# Build the shifu CLI, the relay and the desktop app under several release-profile variants (Cargo's
# CARGO_PROFILE_RELEASE_* overrides, nothing committed) and record each binary's size and clean build time
# (docs/design/performance.md, 2.1). Every build starts from an empty target dir (removed again afterwards), so the
# time includes all dependencies and build scripts; the crates' sources come from ~/.cargo's cache. Slow.
# Times are wall-clock: run it on an otherwise idle machine if the times matter.
#   scripts/perf/release-matrix.sh [variants] [crates] [out dir]
#   e.g. scripts/perf/release-matrix.sh "base safe" "cli remote"
# The app needs the frontend built first: scripts/build-remote-crypto.sh, then npm --prefix app run build.
# Results: <out dir>/matrix.tsv (crate, variant, bytes, seconds) and the binaries. Target dir: target/perf-build.
set -u
W=$(cd "$(dirname "$0")/../.." && pwd)
OUT=${3:-$W/target/perf-matrix}
mkdir -p $OUT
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
    td=$W/target/perf-build
    rm -rf $td
    s=$(date +%s)
    env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID ${=V[$v]} CARGO_TARGET_DIR=$td cargo build --locked --release $args > $OUT/$c-$v.log 2>&1
    rc=$?
    e=$(( $(date +%s) - s ))
    if [ $rc -eq 0 ]; then cp $td/release/$bin $OUT/$c-$v; sz=$(stat -f %z $OUT/$c-$v); else sz=FAIL; fi
    printf '%s\t%s\t%s\t%s\n' $c $v $sz $e >> $LOG
    rm -rf $td
  done
done
echo DONE >> $LOG
