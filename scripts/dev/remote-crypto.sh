#!/bin/sh
# Builds the remote channel's WASM crypto module (remote/crypto/pkg, not committed) when it is missing or older than
# its sources, so that the frontend tests that import it (app/remote/channel.ts) can load. The build itself is
# scripts/build-remote-crypto.sh, the one CI and the packaging scripts run (wasm-bindgen-cli, pinned there, is
# installed into target/remote-tools the first time; the wasm32 target is added with rustup).
# Usage: scripts/dev/remote-crypto.sh
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
module=$root/remote/crypto/pkg/shifu_channel_bg.wasm
glue=$root/remote/crypto/pkg/shifu_channel.js
types=$root/remote/crypto/pkg/shifu_channel.d.ts
if [ -f "$module" ] && [ -f "$glue" ] && [ -f "$types" ]; then
  newer=
  for built in "$module" "$glue" "$types"; do
    [ -n "$newer" ] || newer=$(find "$root/remote/crypto/src" "$root/remote/crypto/Cargo.toml" \
      "$root/remote/crypto/Cargo.lock" "$root/scripts/build-remote-crypto.sh" -newer "$built" -print 2> /dev/null | head -n 1)
  done
  if [ -z "$newer" ]; then
    echo "remote crypto module is up to date: $root/remote/crypto/pkg"
    exit 0
  fi
  echo "remote crypto module is older than $newer: building it again"
else
  echo "remote crypto module is missing: building it"
fi
# The build writes through whatever is at its output paths: a link there, symbolic or hard, could be a file of
# someone else's.
pkg=$root/remote/crypto/pkg
if [ -L "$pkg" ] || { [ -d "$pkg" ] && [ -n "$(find "$pkg" \( -type l -o \( -type f -links +1 \) \) -print | head -n 1)" ]; }; then
  echo "remote-crypto.sh: $pkg is or holds a link (symbolic, or a file with other names); not building through it (nothing was changed)" >&2
  exit 1
fi
bash "$root/scripts/build-remote-crypto.sh"
