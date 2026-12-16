#!/bin/sh
# Clippy exactly as CI runs it (.github/workflows/checks.yml, job "CLI (cargo test)"): the same pinned toolchain, so
# that a newer Rust on this Mac, with lints CI does not know yet, gives the same answer as CI. The toolchain is
# installed with rustup the first time (minimal profile, plus clippy).
# To move to a newer Rust: change `toolchain` below, run this script with --app, fix what it finds, in one pull request.
# Usage: scripts/dev/clippy.sh          the CLI crate (what CI checks)
#        scripts/dev/clippy.sh --app    also the desktop app's crate (app/src-tauri; macOS only, not in CI)
set -eu
toolchain=1.100.0
root=$(cd "$(dirname "$0")/../.." && pwd)
app=
case ${1:-} in
  '') ;;
  --app) app=1 ;;
  *)
    echo 'usage: scripts/dev/clippy.sh [--app]' >&2
    exit 2
    ;;
esac
if ! rustup run "$toolchain" cargo clippy --version > /dev/null 2>&1; then
  rustup toolchain install "$toolchain" --profile minimal --component clippy
fi
clippy() {
  echo "clippy (Rust $toolchain): $1"
  rustup run "$toolchain" cargo clippy --locked --manifest-path "$1" -- -D warnings
}
clippy "$root/Cargo.toml"
if [ -n "$app" ]; then
  # The app crate's build script (tauri-build) writes into app/src-tauri/gen and reads TAURI_* variables that can
  # point it at other folders: the links there are refused first, and it runs with only the allowed variables.
  "$root/scripts/dev/check-links.sh" app/src-tauri/gen
  echo "clippy (Rust $toolchain): $root/app/src-tauri/Cargo.toml"
  "$root/scripts/dev/isolated-test.sh" --allowlist rustup run "$toolchain" cargo clippy --locked \
    --manifest-path "$root/app/src-tauri/Cargo.toml" -- -D warnings
fi
