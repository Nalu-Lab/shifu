#!/bin/zsh
# What a process start costs, and how much of it is loading the macOS frameworks the shifu CLI links
# (docs/design/performance.md, 2.4 and row 17). Builds two control binaries in a temporary folder: a Rust hello world,
# and the same hello world linking AppKit, Foundation, CoreGraphics and LocalAuthentication as the CLI does. Then
# times N runs of each, and of `<shifu binary> help` if one is given, without Shifu's environment and with a temporary
# SHIFU_HOME. Prints the median of 5 batches in ms per run (each run goes through `env`, which adds the same to all).
#   scripts/perf/startup.sh [path/to/shifu]       N=200 by default
# Run it on an otherwise idle machine.
set -eu
n=${N:-200}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/hello/src" "$tmp/home"
cat > "$tmp/hello/Cargo.toml" <<'EOF'
[package]
name = "hello"
version = "0.1.0"
edition = "2024"
[[bin]]
name = "plain"
path = "src/plain.rs"
[[bin]]
name = "frameworks"
path = "src/frameworks.rs"
EOF
print 'fn main() { println!("hi"); }' > "$tmp/hello/src/plain.rs"
# The frameworks stay linked (Rust does not pass -dead_strip_dylibs); the call is never made.
cat > "$tmp/hello/src/frameworks.rs" <<'EOF'
#[link(name = "AppKit", kind = "framework")]
#[link(name = "Foundation", kind = "framework")]
#[link(name = "CoreGraphics", kind = "framework")]
#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" { fn CGMainDisplayID() -> u32; }
fn main() { if std::env::args().count() > 5 { unsafe { CGMainDisplayID(); } } println!("hi"); }
EOF
CARGO_TARGET_DIR="$tmp/target" cargo build -q --release --manifest-path "$tmp/hello/Cargo.toml"
otool -L "$tmp/target/release/frameworks" | grep -q AppKit || { echo 'control binary did not link AppKit' >&2; exit 1; }

now() { perl -MTime::HiRes=time -e 'printf "%.6f", time'; }
time_runs() {
  local results=() s e b i
  for b in 1 2 3 4 5; do
    s=$(now)
    for i in $(seq "$n"); do
      env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID SHIFU_HOME="$tmp/home" "$@" >/dev/null 2>&1 ||
        { echo "failed during timing: $*" >&2; exit 1; }
    done
    e=$(now)
    results+=("$(perl -e "printf '%.2f', ($e - $s) * 1000 / $n")")
  done
  printf '%s\t%s ms (batches: %s)\n' "$*" "$(printf '%s\n' "${results[@]}" | sort -n | sed -n 3p)" "${results[*]}"
}
# Every timed command must succeed once in the same environment first, so a missing or failing binary cannot
# pass for a fast one.
check() {
  env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID SHIFU_HOME="$tmp/home" "$@" >/dev/null 2>&1 ||
    { echo "does not run successfully: $*" >&2; exit 1; }
}
check "$tmp/target/release/plain"
check "$tmp/target/release/frameworks"
if [ -n "${1:-}" ]; then check "$1" help; fi
time_runs "$tmp/target/release/plain"
time_runs "$tmp/target/release/frameworks"
if [ -n "${1:-}" ]; then time_runs "$1" help; fi
