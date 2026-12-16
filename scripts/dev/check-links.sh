#!/bin/sh
# Refuses to let a local check start if a folder that it, or a tool it runs, writes inside this repository is a
# link, or holds a symbolic link or a file with other names (a hard link): writing there could reach a file that is
# not the repository's. Prints each such path and exits 1; exits 0 when there is none. Nothing is changed.
# The folders (relative to the repository; those that do not exist are skipped):
#   app/node_modules/.vite, .vite-temp, .vitest-cache  Vite's and Vitest's caches (the local runs send theirs to a
#                                                      temporary folder; plain `npm test` still writes these)
#   app/dist                                           the frontend build (the local runs build elsewhere)
#   app/src-tauri/gen                                  written by the app crate's build script (clippy --app)
#   remote/crypto/pkg                                  the remote crypto module (scripts/dev/remote-crypto.sh)
#   target/remote-tools                                wasm-bindgen, installed by scripts/build-remote-crypto.sh
# Not checked: cargo's own target folders (cargo makes hard links there itself) and node_modules as a whole (npm ci
# runs only where there is none; see check-all.sh).
# Usage: scripts/dev/check-links.sh [relative folder ...]   (default: all of the above)
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
if [ $# -eq 0 ]; then
  set -- app/node_modules/.vite app/node_modules/.vite-temp app/node_modules/.vitest-cache app/dist \
    app/src-tauri/gen remote/crypto/pkg target/remote-tools
fi
found=
for rel in "$@"; do
  path=$root/$rel
  if [ -L "$path" ]; then
    echo "check-links.sh: $rel is a symbolic link" >&2
    found=1
  elif [ -d "$path" ]; then
    hits=$(find "$path" \( -type l -o \( -type f -links +1 \) \) -print) || {
      echo "check-links.sh: could not read all of $rel" >&2
      found=1
      continue
    }
    if [ -n "$hits" ]; then
      echo "check-links.sh: $rel holds a link (symbolic, or a file with other names):" >&2
      printf '%s\n' "$hits" | head -n 5 | sed "s|^$root/|  |" >&2
      found=1
    fi
  elif [ -e "$path" ] && [ "$(find "$path" -links +1 -print)" ]; then
    echo "check-links.sh: $rel is a file with other names" >&2
    found=1
  fi
done
if [ -n "$found" ]; then
  echo 'check-links.sh: not starting; nothing was changed. Remove or replace those links first.' >&2
  exit 1
fi
