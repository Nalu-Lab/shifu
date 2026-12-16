#!/bin/sh
# Clippy exactly as CI runs it (.github/workflows/checks.yml, job "CLI (cargo test)"): the same pinned toolchain, so
# that a newer Rust on this Mac, with lints CI does not know yet, gives the same answer as CI. The toolchain is
# installed with rustup the first time (minimal profile, plus clippy).
# To move to a newer Rust: change `toolchain` below, run this script, fix what it finds, in one pull request.
# Usage: scripts/dev/clippy.sh          the CLI crate (what CI checks)
set -eu
toolchain=1.100.0
root=$(CDPATH= cd "$(dirname "$0")/../.." && pwd)
if [ $# -ne 0 ]; then
  echo 'usage: scripts/dev/clippy.sh' >&2
  exit 2
fi
if ! rustup which --toolchain "$toolchain" cargo-clippy > /dev/null 2>&1; then
  rustup toolchain install "$toolchain" --profile minimal --component clippy
fi
# The pinned toolchain's own folder goes first on PATH, so a cargo or cargo-clippy installed elsewhere cannot answer.
bin=$(dirname "$(rustup which --toolchain "$toolchain" cargo-clippy)")
echo "clippy (Rust $toolchain): $root/Cargo.toml"
PATH="$bin:$PATH" "$bin/cargo" clippy --locked --manifest-path "$root/Cargo.toml" -- -D warnings
