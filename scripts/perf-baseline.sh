#!/bin/bash
# Print the size numbers of a Shifu build, one "name<TAB>bytes" line each, so a pull request can show before and after
# (docs/design/performance.md). Read-only: it never starts Shifu and never changes the build.
#
#   scripts/perf-baseline.sh                 the desktop build cache's Shifu.app, plus app/dist and remote/web-dist
#   scripts/perf-baseline.sh path/Shifu.app  that bundle (an installed one is fine: it is only read)
#   scripts/perf-baseline.sh path/to/binary  one Mach-O binary
#   ZIP=1 scripts/perf-baseline.sh ...       also the zipped bundle's size (what a download costs; takes a few seconds)
#
# Compare two runs with: diff <(scripts/perf-baseline.sh old.app) <(scripts/perf-baseline.sh new.app)
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)

bytes() { if [ -d "$1" ]; then find "$1" -type f -print0 | xargs -0 stat -f %z | awk '{s+=$1} END {print s+0}'; else stat -f %z "$1"; fi; }
row() { printf '%s\t%s\n' "$1" "$2"; }

# One Mach-O: file size, the code, the read-only data (embedded assets live in __TEXT,__const), unwind tables, the
# symbol table and the count of symbols (what strip removes).
macho() {
  local name=$1 f=$2 sections
  [ -f "$f" ] || return 0
  row "$name" "$(bytes "$f")"
  sections=$(size -m "$f" 2>/dev/null || true)
  row "$name:__text" "$(awk '/Section __text:/ {print $3; exit}' <<<"$sections")"
  row "$name:__TEXT,__const" "$(awk '/^Segment __TEXT/ {t=1} /^Segment __DATA/ {t=0} t && /Section __const:/ {print $3; exit}' <<<"$sections")"
  row "$name:__eh_frame+__gcc_except_tab" "$(awk '/Section (__eh_frame|__gcc_except_tab):/ {s+=$3} END {print s+0}' <<<"$sections")"
  row "$name:__LINKEDIT" "$(awk '/^Segment __LINKEDIT:/ {print $3; exit}' <<<"$sections")"
  row "$name:symbols(count)" "$(nm "$f" 2>/dev/null | wc -l | tr -d ' ')"
}

app_bundle() {
  local app=$1 r
  r="$app/Contents/Resources"
  row "app.total" "$(bytes "$app")"
  macho "app.shifu-app" "$app/Contents/MacOS/shifu-app"
  macho "app.bin/shifu" "$r/bin/shifu"
  macho "app.bin/tmux" "$r/bin/tmux"
  macho "app.remote/shifu-remote" "$r/remote/shifu-remote"
  if [ -d "$r/remote/web" ]; then row "app.remote/web" "$(bytes "$r/remote/web")"; fi
  if [ -d "$r/helpers" ]; then row "app.helpers" "$(bytes "$r/helpers")"; fi
  if [ "${ZIP:-0}" = 1 ]; then
    local tmp
    tmp=$(mktemp -d)
    ditto -c -k --keepParent --norsrc "$app" "$tmp/app.zip"
    row "app.zip" "$(bytes "$tmp/app.zip")"
    rm -rf "$tmp"
  fi
}

# A frontend build: everything, then by kind. The desktop app embeds app/dist in shifu-app's __TEXT,__const.
dist() {
  local name=$1 d=$2 ext
  [ -d "$d" ] || return 0
  row "$name" "$(bytes "$d")"
  for ext in js css wasm webp png svg; do
    row "$name:*.$ext" "$(find "$d" -type f -name "*.$ext" -print0 | xargs -0 stat -f %z 2>/dev/null | awk '{s+=$1} END {print s+0}')"
  done
  row "$name:largest.js" "$(find "$d" -type f -name '*.js' -print0 | xargs -0 stat -f %z 2>/dev/null | sort -n | tail -1)"
}

target=${1:-}
if [ -z "$target" ]; then
  cache=$(cd "$root" && python3 scripts/build-cache.py path --kind desktop 2>/dev/null || true)
  target="$cache/release/bundle/macos/Shifu.app"
  [ -d "$target" ] || target=""
fi
if [ -n "$target" ] && [ -d "$target" ]; then
  app_bundle "$target"
elif [ -n "$target" ] && [ -f "$target" ]; then
  macho "$(basename "$target")" "$target"
else
  echo "No Shifu.app built yet (npm --prefix app run build:desktop); showing the frontend builds only." >&2
fi
if [ -z "${1:-}" ]; then
  dist "app/dist" "$root/app/dist"
  dist "remote/web-dist" "$root/remote/web-dist"
fi
