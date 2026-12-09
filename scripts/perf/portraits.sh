#!/bin/bash
# Re-encode the painted cat portraits the way row 1 of docs/design/performance.md proposes and print the byte totals
# before and after (all, full portraits, faces). Reads app/src/assets/cats/painted and writes only into a new folder.
#   scripts/perf/portraits.sh <new out dir> [quality, default 85]     needs cwebp (brew install webp)
# Full portraits become 304x342 (2x their 152 px box), faces 96x96; lossy, alpha quality 90.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:?usage: portraits.sh <new out dir> [quality]}
quality=${2:-85}
[ -e "$out" ] && { echo "out dir already exists, give a new one: $out" >&2; exit 2; }
command -v cwebp >/dev/null || { echo 'cwebp not found (brew install webp)' >&2; exit 1; }
src="$root/app/src/assets/cats/painted"
mkdir -p "$out"
for f in "$src"/*.webp; do
  case $f in *-face.webp) size=(96 96) ;; *) size=(304 342) ;; esac
  cwebp -quiet -q "$quality" -alpha_q 90 -m 6 -resize "${size[@]}" "$f" -o "$out/$(basename "$f")"
done
sum() { find "$1" -maxdepth 1 -type f -name "$2" -print0 | xargs -0 stat -f %z | awk '{s+=$1} END {print s+0}'; }
for d in "$src" "$out"; do
  all=$(sum "$d" '*.webp'); faces=$(sum "$d" '*-face.webp')
  printf '%s\tfiles %s\tall %s\tfull %s\tfaces %s bytes\n' "$d" "$(find "$d" -maxdepth 1 -name '*.webp' | wc -l | tr -d ' ')" "$all" "$((all - faces))" "$faces"
done
