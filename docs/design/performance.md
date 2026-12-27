# Performance: faster, less memory, smaller

Eddie, 2026-12-08: "can us make shifu to run faster and save memory while making it smaller". This is step one:
where the time, memory and bytes go today, measured where it could be measured, and a ranked list of small changes.
Nothing here is implemented yet.

Numbers were taken on the development Mac (Apple M6, 12 cores, 24 GB, macOS 27) on 2026-12-08. The installed app is
0.4.16; fresh builds are of `main` at 94e48a2 (0.4.21). File and binary sizes are byte counts in MB = 10^6 bytes; memory and disk-usage figures are in MiB = 2^20 bytes, as `footprint`, `vmmap`, `top`, `du -h` and the scripts here report them (macOS's tools print MiB as "MB"). **Measured** numbers say how they were
measured; **est.** marks an estimate and says how it was made.

## 1. In one page

| | Today | Where it goes | Biggest safe win |
|---|---|---|---|
| App size | Shifu.app 65.7 MB, 41.9 MB zipped alone (0.4.16) | `shifu-app` 50.9 MB, of which 29.3 MB are cat portraits embedded in the binary; symbols and unwind tables; no LTO | Re-encode the portraits and use strip + fat LTO + one codegen unit: `shifu-app` 52.4 → 16.9 MB (measured), app est. ~68 → ~28 MB |
| Memory | About 1.0 GiB footprint for Shifu's own processes | The window's WebKit process: **842 MiB** footprint, 508 MiB of it "Untagged" pages that macOS has swapped out because nothing touches them | Send terminal output over a channel or a pull instead of one `eval` per chunk (in a benchmark, the eval path kept ~55 MiB per 314 MiB delivered; the alternative returned to baseline) |
| Idle CPU | About 8–9% of one core across Shifu's processes | App 2.0%, WebKit page 1.8–2.4%, WebKit GPU 1.7–2.2%, tmux 0.9%, 4 stray `shifu sidebar` 0.8% | Fewer endless CSS animations (headless: 6–18 ms/s of main-thread work with them, 0.8 ms/s without) |
| Process churn | ~280 short-lived subprocesses a minute from the app with 20 agents (est., from code) | `tmux list-panes` every 500 ms, `git branch` per folder every 5 s, `ps`/`pgrep`/`tmux` every 5 s | Read `HEAD` instead of running `git`; slow, while hidden, only what notifications do not depend on |

## 2. Baseline

### 2.1 Size

Installed 0.4.16 (`scripts/perf-baseline.sh ~/Applications/Shifu.app`, `ZIP=1` for the zip):

| Part | Bytes | Notes |
|---|---|---|
| Shifu.app | 65.7 MB | zipped alone 41.9 MB (`ZIP=1` archives only `Shifu.app`; the release zip also carries `bin/`, `helpers/`, scripts and docs, so it is larger) |
| `Contents/MacOS/shifu-app` | 50.9 MB | `__text` 9.9 MB, **`__TEXT,__const` 30.9 MB**, unwind tables 2.4 MB, `__LINKEDIT` 6.9 MB, 47,957 symbols |
| `Resources/remote/shifu-remote` | 7.3 MB | `__text` 3.7 MB, `__LINKEDIT` 1.9 MB, 16,717 symbols |
| `Resources/remote/web` | 0.5 MB | phone page: 355 KB JS, 146 KB wasm |
| `Resources/bin/shifu` | 3.6 MB | `__text` 2.0 MB |
| `Resources/bin/tmux` | 2.1 MB | already small (248 symbols) |
| `Resources/helpers` | 1.2 MB | Computer Use helper |

What fills `__TEXT,__const` in `shifu-app`: Tauri embeds `app/dist` in the binary. Fresh `npm run build` in `app/`
(`scripts/perf-baseline.sh` prints the same rows):

| `app/dist` | Bytes |
|---|---|
| everything | 31.3 MB |
| `*.webp` (288 painted cat portraits, `app/src/assets/cats/painted`) | **29.4 MB** |
| `*.png` (7 bot and animal portraits) | 0.37 MB |
| JS (one chunk) | 1.17 MB (341 KB gzip; Tauri stores it brotli-compressed) |
| CSS | 223 KB (160 KB of it is `dockview.css` with every theme) |
| wasm (remote-control channel, loaded lazily) | 146 KB |

The portraits are lossless WebP (VP8L): 216 full portraits at 384×432 shown at 152×152 CSS pixels
(`botpicker.css:137`), and 72 faces at 256×256 shown at 22–28 CSS pixels (`style.css:543`, `:552`). WebP does not
compress further, so they cost their full size in the binary and in the download.

Release profiles: no `Cargo.toml` sets a `[profile.release]`, so all three binaries build with Cargo's defaults
(opt-level 3, no LTO, 16 codegen units, unwinding panics, `strip = "debuginfo"` — the symbol table stays). The
comment in `app/src-tauri/Cargo.toml` that "the app ships as a debug build" is out of date: `package.sh` runs
`tauri build`, which builds `release`. Nothing is duplicated in a way that matters: `cargo tree -d` lists only
small duplicates (`syn`, `thiserror`, `getrandom`, `base64`, `hashbrown`, `indexmap`, `miniz_oxide`, …), 398 crates
in the app, 208 in the relay, 104 in the CLI.

**Release-profile matrix** (measured: each variant built with `cargo build --locked --release` and
`CARGO_PROFILE_RELEASE_*` overrides, one target dir per crate shared by the variants — a profile change recompiles
every crate, and the sizes do not depend on what else is in the target dir; the app with `--features tauri/custom-protocol` as `tauri build` does; script
in section 6). Bytes of the binary:

| Variant | `shifu-app` | `shifu-remote` | `shifu` CLI |
|---|---|---|---|
| default (today) | 52.44 MB | 7.36 MB | 4.42 MB |
| `strip = "symbols"` | 45.58 (−6.86) | 5.67 (−1.69) | 3.66 (−0.76) |
| `lto = "thin"` | 52.82 (+0.38) | 7.40 (+0.04) | 4.45 (+0.04) |
| `lto = "fat"` | 46.17 (−6.27) | 5.60 (−1.76) | 3.77 (−0.65) |
| `codegen-units = 1` | 45.83 (−6.61) | 5.66 (−1.70) | 3.78 (−0.64) |
| `opt-level = "s"` | 54.10 (+1.66) | 7.69 (+0.33) | 4.85 (+0.43) |
| `opt-level = "z"` | 53.64 (+1.20) | 7.92 (+0.56) | 4.83 (+0.41) |
| `panic = "abort"` | 45.84 (−6.60) | 5.69 (−1.67) | 3.77 (−0.65) |
| **strip + fat LTO + 1 CGU** | **41.96 (−10.47, −20%)** | **4.12 (−3.25, −44%)** | **3.19 (−1.23, −28%)** |
| same + `opt-level = "s"` | 39.62 (−12.82, −24%) | 3.39 (−3.97, −54%) | 2.68 (−1.74, −39%) |
| strip + fat LTO + 1 CGU + abort | 39.15 (−13.28) | 3.39 (−3.97) | 2.71 (−1.71) |

**Both together** (measured: the re-encoded portraits below copied into `app/src/assets`, `npm run build`, then the
strip + fat LTO + 1 CGU build): `shifu-app` **16.90 MB**, down from 52.44 MB (−68%); `__TEXT,__const` 6.0 MB,
`__LINKEDIT` 0.2 MB. With the relay and CLI on the same profile, a 0.4.21 Shifu.app would be about 28 MB instead of
about 68 MB (est.: the measured parts summed with tmux, the phone page and the helper unchanged).

Notes: a fresh 0.4.21 `shifu-app` (52.4 MB) is 1.5 MB larger than the installed 0.4.16 one. Single settings
overlap: fat LTO and one codegen unit each remove the cross-unit duplication, so their gains do not add; `strip`
adds on top of both. `opt-level = "s"` alone makes the binaries *larger* (less inlining without LTO, so more
call-site glue), but it shrinks them once LTO is on. Clean release build times, default → strip + fat LTO + 1 CGU
(measured with `scripts/perf/release-matrix.sh "base safe"`: every build from an empty target dir, dependencies and
build scripts included; one run each, wall clock, other agents may have been building on the same Mac): CLI 19 s →
70 s, relay 33 s → 65 s, app 65 s → 224 s. The sizes matched the matrix above to the byte.

**Portrait re-encoding** (measured: `cwebp` 1.6 on all 288 files with `scripts/perf/portraits.sh`; the other rows
used the same `cwebp` options without `-resize`, and `-lossless -z 9` with it):

| Encoding | All 288 | Full (216) | Faces (72) |
|---|---|---|---|
| today: lossless, 384×432 / 256×256 | 29.26 MB | 25.02 MB | 4.24 MB |
| lossy q85 (alpha q90), same size | 6.81 MB | 5.84 MB | 0.96 MB |
| **lossy q85, full 304×342 (2× the 152 px box), faces 96×96** | **4.39 MB (−24.9)** | 4.13 MB | 0.26 MB |
| lossless, same reduced sizes | 15.68 MB | 14.94 MB | 0.74 MB |

A side-by-side look at one portrait (calico, folded, long, amber) showed no visible difference at the size it is shown; all of them need a look
before shipping (section 5, PR 1).

### 2.2 Memory (running system)

Measured with `footprint <pid>` and `vmmap -summary <pid>` (no sudo, no prompt), `ps -axo pid,ppid,rss,etime,time,command`:

| Process | Footprint | Notes |
|---|---|---|
| WebKit WebContent of the app window | **842 MiB** | RSS only 300 MiB. `vmmap`: "Untagged" 508 MiB *swapped* in 9,505 regions (pages not touched for long enough that macOS compressed or swapped them), "WebKit Malloc" 234 MiB dirty, JIT code 11 MiB |
| `shifu-app` | 82 MiB | 52 MiB malloc, 12 MiB WebKit malloc, 18 MiB clean mapped files |
| WebKit GPU of the app | 80 MiB | |
| tmux server (`-L shifu-app`, ~30 panes, `history-limit 50000`) | 13 MiB | |
| `shifu-remote serve` | 6.8 MiB | idle relay |
| `shifu sidebar` × 4 | 2.9 MiB each | RSS 7 MiB each; see 3.2 |
| `tmux attach` × 8 (one per attached terminal) | RSS 0.8–5 MiB each | |
| Browser Use daemon (`cliDaemon.js colab`) and its Chrome | 82 MiB + ~420 MiB | only while a Browser Use session is open; see 3.2 |

The page's own data is small. In headless Chromium (section 2.4) the real `main.ts` with 30 conversations holds a
10.7 MiB JS heap and ~1,400 DOM nodes. xterm keeps 1,000 lines of scrollback by default, but agents run in tmux's
alternate screen, so each terminal holds about two screens: est. 144–240 KB per terminal (rows × columns × 12 bytes),
worst case 2.4 MiB. Computer-use screenshots and preview blob URLs are capped and revoked. So the 842 MiB is not
live application data; section 3.2 shows what is most likely holding it.

### 2.3 CPU (running system)

| Process | Average since start (`ps` CPU time ÷ elapsed) | Now (`top -l 3 -s 5`) |
|---|---|---|
| `shifu-app` | 2.66% (196.8 CPU-min in 5 d 3 h) | 2.0–2.1% |
| WebKit WebContent | 2.34% (173.3 CPU-min) | 1.8–2.4% |
| WebKit GPU | 1.23% (90.9 CPU-min) | 1.7–2.2% |
| tmux server | 0.78% (278 CPU-min in 24 d 20 h) | 0.9% |
| `shifu sidebar` × 4 | 0.45% each (~160 CPU-min in 24 d) | 0.2% each |
| `shifu-remote` | 0.02% | 0.0% |

Together about 8–9% of one core at the time of measuring, and about 8.8% averaged since each process started.

### 2.4 Experiments

**WebKit delivery benchmark** (measured; `scripts/perf/webkit-delivery.swift`): an off-screen `WKWebView` (no window) receives
16 KiB terminal-like chunks (escape sequences, box drawing, CJK) three ways. Fresh WebContent footprint is ~12 MiB.

| Delivery | Delivered | WebContent CPU | Footprint after | After 15 s idle |
|---|---|---|---|---|
| one `evaluateJavaScript` per chunk with the data inlined — what Tauri's `emit` does (`tauri-2.12.5/src/event/mod.rs:194`) | 314 MiB | 3.8 s | 64 MiB | 65 MiB |
| same | 942 MiB | 10.6 s | 117 MiB | **133 MiB** |
| a tiny eval per chunk, bytes fetched as an ArrayBuffer — what a Tauri `Channel` does for ≥ 1 KiB | 314 MiB | 4.6 s | 34 MiB | 31 MiB |
| same | 942 MiB | 8.8 s | 45 MiB | 40 MiB |
| page pulls batches (one call, many fetches) | 942 MiB | 6.5 s | 62 MiB | **14 MiB** |

The eval path keeps memory that grows with the volume delivered and is not given back after the page goes idle;
the pull path returns to baseline. This fits the 508 MiB of swapped-out "Untagged" pages in the real WebContent.
It is a strong lead, not proof: the real chunks are usually smaller than 16 KiB, and the agents snapshot (also an
`emit`, about twice a second while agents work) goes the same way.

**Headless frontend idle profile** (measured; `scripts/perf/frontend-idle.mjs`): the real `main.ts` in headless Chromium against
a fake backend (the pattern of `app/tests/sleep-idle.test.mjs`), 30 conversations, 20 s window, Chrome DevTools
Protocol `Performance.getMetrics`:

| Scene | Main-thread task time | Style recalcs | JS heap | DOM nodes |
|---|---|---|---|---|
| 0 running | 6.1 ms/s | ~60 /s | 10.7 MiB | 1,410 |
| 10 running | 13.3 ms/s | ~60 /s | 10.6 MiB | 1,305 |
| 30 running | 18.4 ms/s | ~60 /s | 10.5 MiB | 1,202 |
| 0 or 10 running, CSS animations off | **0.7–0.8 ms/s** | 0.45 /s | 11.1 MiB | 1,413 |

Script time is ~0.1 ms/s in every row: the idle cost is the endless CSS animations, which restyle at 60 frames a
second (`style.css:562-563` header cat, `:1476` `dot-pulse` on `box-shadow`, `:1522` `dot-spin`, `:4055`
`watch-breathe`). Chromium is not WebKit; on the Mac the same frames also cost the WebKit GPU process.

**CLI start** (measured on a quiet machine with `scripts/perf/startup.sh target/release/shifu`: median of 5 × 200
runs, each through `env`): `shifu help` 4.7 ms; the script's control binaries, a hello-world Rust binary 2.75 ms
and the same binary linking AppKit, Foundation, CoreGraphics and LocalAuthentication (as the CLI does, for
`src/browser/focus.rs:40`, `src/computer/foreground.rs:226` and `src/sign_auth.m`) 4.56 ms. So est. about 1.8 ms of
every `shifu` start is loading frameworks most commands never use; that is the controls' difference, and the CLI
itself has not been measured without them. It matters because every
agent tool call runs two hooks (`PreToolUse`, `PostToolUse`); the LTO profile does not change start time (4.6–4.9 ms).

## 3. Where it goes

### 3.1 Size

1. **Cat portraits, 29.3 MB of 65.7 MB.** Lossless and 2–9× the pixels they are drawn at. Re-encoding saves 24.9 MB
   of asset bytes, so of the app (measured above), and est. about the same of the download: WebP does not compress
   further. Neither zip was rebuilt with the new portraits.
2. **Symbols and codegen**, 6.9 MB of `__LINKEDIT` plus cross-unit duplication: strip + fat LTO + one codegen unit
   (measured above).
3. **Unwind tables**, 2.4 MB in `shifu-app`: `panic = "abort"` removes most of them, but `src/hook.rs:289-290` and
   `src/computer/mcp.rs:796` rely on `catch_unwind` (a hook must never fail its agent), and in the app a panic in a
   PTY thread would end the whole app. Not recommended for the CLI; for the app only with care (row 14).
4. **JS and CSS**, 1.4 MB, compressed in the binary, so small on disk. The single 1.17 MB chunk is dockview 348 KB,
   xterm 331 KB, markdown-it family 98 KB, and app code (measured with `scripts/perf/bundle-attribution.mjs`); it
   matters for start-up parse time, not size.

### 3.2 Memory

1. **Terminal output and the agents list arrive as JavaScript programs.** `pty.rs:90` emits each output batch with
   `app.emit("pty-data", {id, data: String, seq})`; Tauri turns that into `webview.eval("(function(){ … payload: <JSON>
   … })()")`. Every chunk becomes new JS source (escape sequences as 6-byte `\u001b`, 2 bytes per character once one
   box-drawing or CJK character appears), compiled and run once. The benchmark above shows this path retaining
   memory that the pull path does not. The agents snapshot (`agents.rs:305-322`) uses the same path.
2. **Terminals nobody sees stay attached.** Inactive tabs use `renderer: "always"` (`workspace.ts:370`) and up to 6
   parked panels stay attached for 10 minutes (`terminal.ts:716-718`). Each attached terminal keeps an xterm, a
   `tmux attach` client, 3 threads in the app, and receives all its output. Small each (est. 0.2–2.4 MiB in the page,
   1–5 MiB for the client), but it is all the output volume of point 1.
3. **Browser Use keeps a Chrome per session for up to an hour.** `shifu browser … open` starts Playwright's
   `cliDaemon.js` (detached, parent 1) with `--persistent` (`src/browser/runtime.rs:411-435`). Its own idle timer is
   one hour, only for headless sessions; headed and attached ones never time out; nothing in Shifu stops it on
   conversation end or app quit. One daemon per session name: 82 MiB node + ~420 MiB Chrome. On disk
   `~/Library/Caches/ms-playwright/daemon` holds 3.0 GiB in 146 profile folders and `~/.shifu/browser/sessions` 231
   MiB; nothing prunes them. The profiles are kept on purpose (logins survive `close`/`open`), so only the session files
   are candidates for cleanup. Playwright already accepts `--idle-timeout=<ms>` on `open`/`attach`.
4. **The search cache** (`search.rs:180`) keeps the message text of every conversation with a session id, exited
   ones included, and grows without a bound. Bounded today by the app's 82 MiB total, so not urgent.
5. **Four `shifu sidebar` processes** (2.9 MiB each) are leftovers: children of the app's tmux server, run from
   `~/.cargo/bin/shifu`, 16–24 days old. The app does not start sidebars. They are a CPU problem more than a memory
   one (3.3).

### 3.3 Idle CPU and process churn

Backend (from code; spawn counts are period × spawns per tick, est. 2–5 ms of CPU per short spawn across client and
tmux server). Nothing in the backend slows down when the window is hidden; 0.4.17 (#362) paused only frontend work.

| What | Where | Period | Work | Slows when hidden |
|---|---|---|---|---|
| Agents watcher | `agents.rs:308` (`POLL` :16) | 500 ms | `tmux list-panes -a`, reads every agent record, emits the whole list on any change; `git branch --show-current` per folder every 5 s (`BRANCH_TTL`) | no |
| Transcript loop | `main.rs:1037-1056` | 2 s | re-reads every agent record; a missing Codex transcript walks up to 200,000 entries every 2–16 s | no |
| Limits | `limits.rs:611` (`POLL` :20) | 3 s | walks all of `~/.codex/sessions` (447 files today, growing) | no |
| Quota probes | `limits.rs:272`, `:288` | 300 s; 60 s while the page asks | starts `claude --print …`, `codex app-server`, `agy`, `bl`, `curl` (those installed); est. 1–3 CPU-s per round | partly |
| Qwen, CodeBuddy | `limits.rs:568`, `:603` | 30 s | re-parses two days of jsonl | no |
| Fullscreen | `fullscreen.rs:31` | 150 ms | hops to the main thread ~400 times a minute | no |
| Computer-use watch | `computerwatch.rs:488` | 500 ms | readdir + parse | no |
| Power | `power.rs:198`, `:184` | 1 s; 15 s `pmset` ×2 when keep-awake + lid are on | | no |
| Memory line | `memory.ts:325` → `resources.rs:127` | 5 s shown, 60 s hidden | `ps -axo`, `pgrep -f com.apple.WebKit`, 2× `tmux list-panes`, `tmux display-message` | yes |

With 20 live agents in 8 folders and the window shown, that is about 120 `tmux` + 96 `git` + 60 memory-line spawns
a minute (est. ~280; ~222 hidden). Each `shifu sidebar` adds 10 full redraws a second whether or not anything
changed and one `tmux display-message` a second (`src/sidebar.rs:453`), which matches its measured 0.45%.

Frontend (headless profile above, and code): the endless CSS animations are the idle cost. They pause when
`document.hidden` (`visibility.ts:30`, `style.css:1562`) but not when the window is shown and unfocused, which is
how it sits whenever another app is in front. (The computer-use activity marker is meant to keep animating then:
`docs/COMPUTER-USE.md:330`.) `power.ts:46` (1 s) and `mascots.ts:101-103` timers keep running
hidden, but they are cheap.

Per-output: each batch is copied 4 times in the backend (`pty.rs:388-399`, `:486`), escaped to JSON, evaluated on
the app's main thread and parsed as JS in WebContent; the page acknowledges with an `invoke("pty_ack")` at most
every 5 ms per terminal (`ptybus.ts:23`), up to 200 IPC calls a second for a busy terminal. Inactive tabs keep
parsing *and* rebuilding their DOM rows for every output (xterm's IntersectionObserver still counts a
`visibility: hidden` screen as visible; dockview hides tabs that way). Est. ~75% of xterm work is for terminals
nobody sees (8 attached, 1–2 on screen).

Per-keystroke: one `pty_write` invoke per key plus `spawn_blocking` and a channel hop (`main.rs:58`); light. Mouse
motion in tmux mouse mode is one invoke per move (`terminal.ts:561-571`); link hover resolves paths per row.

### 3.4 Start-up

`main()`/`setup()` only read small files and start threads (the one exception: lid recovery runs `pmset` before the
window when keep-awake and the lid setting are both on). The page then waits on about 11 backend calls in a row
before it draws (`main.ts:154`–`:749`; the page is added at about `:801`; `index.html` is an empty `#app`), the
slowest being `agents_list`, which waits behind the watcher's tmux read. In parallel the app starts `claude`,
`codebuddy`, `agy`, `opencode`, `pi` for the model list, the quota probes, a login-shell PATH read, and the search
warm-up that reads every transcript (~1 s per 150 MB by the code's own comment). Est. 5–10 CPU-s in child processes
in the first minute; none of it blocks the window, but it competes with it.

## 4. Ranked changes

Gain: measured where it says so, otherwise est. with the basis. Risk: what could break. Effort: S ≤ a day, M a few
days, L a week or more.

| # | Change | Expected gain | Risk | Effort | How to verify |
|---|---|---|---|---|---|
| 1 | Re-encode the cat portraits: lossy WebP q85, full 304×342, faces 96×96 (a build step or committed files) | **−24.9 MB** of embedded assets, so of the app (measured: portrait bytes 29.26 → 4.39 MB); release zip est. ~−24 MB (WebP does not recompress; the zip itself was not rebuilt) | Low: visual quality; check every portrait at 1× and 2× | S | `scripts/perf-baseline.sh` `app/dist:*.webp`; screenshots of picker, sidebar, header |
| 2 | `[profile.release]` strip = "symbols", lto = "fat", codegen-units = 1 in all three `Cargo.toml` | app −10.47 MB, relay −3.25 MB, CLI −1.23 MB (measured) | Low: longer clean release builds (measured 2–3.7×, app 65 → 224 s); crash reports lose symbol names (keep a dSYM or build with `split-debuginfo` if wanted) | S | perf-baseline before/after; full `cargo test`; smoke the packaged app only under a separate macOS account or in a VM, following `docs/RELEASING.md:208` there (a release build reads and writes the account's real computer-use folder whatever its environment); never in Eddie's account; with Eddie's OK first (section 6, "Running the app") |
| 3 | Fewer endless animations: while the window is unfocused as well as hidden, stop the decorative ones (header cat `cat-nod`/`cat-tilt`) and show a static "running" mark instead of `dot-spin`; keep the signals someone may be watching from another app — the needs-approval pulse, moved from `box-shadow` to compositor-only `opacity`/`transform`, and the computer-use activity marker, which `docs/COMPUTER-USE.md:330` says animates whenever the window is visible | Page main thread 6–18 → ~0.8 ms/s with all animations off (measured headless), so this partial version saves up to that much; est. 1–3% of a core across WebContent + GPU on the Mac | Low: looks less alive | S | `scripts/perf/frontend-idle.mjs` scenes; `top` of a dev instance's WebContent/GPU; the activity marker still animates in an unfocused, visible window (`app/tests/computer-watch.test.mjs` scenes) |
| 4 | Terminal output without `eval`: raw bytes per PTY over a `tauri::ipc::Channel`, or a pull (`pty_read` returning bytes, which also replaces `pty_ack`, but advances flow control only for bytes xterm's write callback has reported written, not for bytes merely fetched: `app/src/ptybus.test.ts:109` covers the difference); `term.write(Uint8Array)` | Est. most of the WebContent growth (benchmark: 65–133 MiB kept per 314–942 MiB vs 14 MiB); fewer copies and no JSON escaping | Medium: ordering, flow control, reattach; tests exist for flow control | M | `scripts/perf/webkit-delivery.swift`-style soak on a dev build; `footprint` of a dev instance (run as in section 6, "Running the app") after replaying a recorded stream |
| 5 | Draw less for terminals nobody sees: `display: none` (or `content-visibility: hidden`) on hidden tab hosts so xterm stops rebuilding rows, and a smaller park limit/time. Not withholding acknowledgements for off-screen terminals: output no terminal will write is acknowledged at once by design, so it never holds a PTY back (`app/src/ptybus.test.ts:133`) | Est. the DOM-row rebuilding of inactive tabs, a large part of the ~75% of xterm work for unseen terminals (parsing continues); fewer `tmux attach` clients with a smaller park limit | Low–medium: OSC 52 visibility check (`terminal.ts:198`), focus timing, repaint on show | S–M | headless scene with 6 hidden + 1 shown terminal replaying output; plus a terminal-switch test that types right after returning to a hidden or parked pane and checks that the keys reach that pane and no other (lost keystrokes are why panels are parked, `terminal.ts:712`); `ptybus.test.ts` unchanged and passing |
| 6 | Agents watcher: read `HEAD` directly instead of spawning `git` — walking up from the conversation's folder as git does, following a `.git` file to a worktree's or submodule's git dir, and showing nothing for a detached HEAD like `git branch --show-current`; later a tmux control-mode client + folder watch instead of polling. Keep the 500 ms read of records and panes, hidden or not: notifications are derived from this snapshot (`app/src/main.ts:207`) and matter most when the window is hidden, and pane liveness decides "exited" (`agents.rs:513`) | −96 git spawns/min shown and hidden (est. from code, 8 folders); control mode later removes the ~120 tmux spawns/min; est. 0.3–1% of a core system-wide | Low for HEAD reading; medium for control mode | S, then L | unit tests for HEAD parsing (subfolder, worktree, submodule, detached); `asking_for_a_branch_never_waits_for_git` (`agents.rs:353`) still passes; spawn count by `ps` sampling on a dev instance |
| 7 | Agents snapshot over a channel; later only changed agents, and repaint only changed rows. A delta must still carry removals and the list number that orders snapshots against `agents_list` replies, and deltas alone cannot recover a missing baseline: `watchAgents` drops the catch-up read when any event arrived during it (`app/src/agentwatch.ts:13`), so either each subscription starts with a full snapshot, or each delta names the base sequence it applies to and the page asks for a full snapshot on a mismatch | Est. less WebContent growth (same mechanism as 4) and CPU while agents work | Low–medium | M | `the_watcher_sends_again_whenever_the_page_holds_another_list` (`agents.rs:625`) and `drops a list read before the one already shown` (`app/src/store.test.ts:82`) still pass; `app/src/agentwatch.test.ts:22` extended to two agents, where an event for one arrives during the catch-up read and the other's state must still show; payload size/rate logged in a dev instance run as in section 6, "Running the app" |
| 8 | Browser Use: pass `--idle-timeout` on `open` for headless sessions only (e.g. 15 min instead of Playwright's one hour, which `docs/BROWSER-USE.md:44` promises today — update that line), and when a conversation ends, `close` its own Shifu-launched session. Headed sessions (the person may be logging in) and attached ones are left alone: an attached browser is the person's, and `detach` is the only way Shifu lets go of it (`docs/BROWSER-USE.md:70`). Automatic cleanup only of disposable, Shifu-owned files (session snapshots and logs under `~/.shifu/browser/sessions`); never profiles: they hold the logins and site data Shifu keeps across `close`/`open` on purpose, and `--profile` folders are the person's (`docs/BROWSER-USE.md:48`) | ~500 MiB per idle headless session, freed ~45 min sooner (est. from the measured daemon + Chrome footprint); up to 231 MiB of session files on disk (the 3 GiB of profiles stay) | Low: lost tabs; the next command must re-open (turn "not open" into a clear next step) | S | temporary `SHIFU_BROWSER_HOME`, 5 s timeout: daemon and Chrome leave `ps`; after the idle exit a persistent profile still has its cookie login on the next `open`, and a `--profile` folder is untouched; a headed session and an attached one are still there after the timeout and after their conversation ends, and the person's browser keeps all its tabs |
| 9 | Quota probes only while the limits bar is visible (one at once when it appears), ~30 min otherwise. Not skipping the Claude probe when the status-line file is fresh: a status-line redraw can rewrite cached quota without fetching it (`limits.rs:325`, test `claude_statusline_redraw_cannot_replace_a_successful_quota_query`) | Est. 0.3–1% of a core unfocused, 2–5% focused, in child processes | Low: numbers up to ~30 min old until the bar shows | S | count probe spawns over 10 min; the `limits.rs` tests still pass |
| 10 | A backend "hidden" flag from the page, back to full rate (with one immediate round) as soon as the window shows: slow fullscreen only while hidden (while shown it keeps polling: the title-bar strip slides in and out without any fullscreen transition and has no notification of its own, `app/src-tauri/src/fullscreen.rs:28`, so AppKit fullscreen notifications cannot replace it), the 3 s Codex limits walk (every date folder still read: a conversation past midnight keeps writing its original day's file), computer-use 500 ms, the 30 s readers. The 2 s pending-question scan stays at 2 s: it feeds the "needs you" state that notifications come from | Est. ~10 wake-ups/s → ~2; less file traffic while hidden | Low | M | `newest_file_by_modification_time_wins_even_in_an_old_date_folder_and_only_the_tail_is_read` (`limits.rs:776`) still passes; `top` wake-ups of a dev instance (section 6, "Running the app") hidden vs shown |
| 11 | `shifu sidebar`: rebuild the view only when its inputs change or a shown time ticks over, instead of every 100 ms | Up to 0.45% per sidebar: that is each sidebar's measured total average CPU (the baseline, `ps` in 2.3), so the saving is at most that (est.); 4 running here | Low | S | `ps` CPU time of a sidebar in a private tmux server |
| 12 | Memory line via libproc (`proc_listpids`/`proc_pidinfo`) instead of `ps`/`pgrep`. The `tmux` lookup stays, unless the watcher's pane snapshot is widened to cover unclaimed panes and their session names: today it lists only `pane_id`, `pane_dead`, `window_id`, `pane_index`, `pane_pid` and the title, and is empty whenever no agent record names a pane (`src/tmux.rs:227`), which would hide orphaned terminals exactly when no conversation claims them | −24 spawns/min shown, −2/min hidden: the `ps` and `pgrep` of each refresh, every 5 s shown and 60 s hidden; the three `tmux` calls stay (from code: `resources.rs:127`, `memory.ts:33`) | Low | S | the `resources.rs` tests still pass; a unit test against `ps` output; Process Monitor still lists one orphaned pane (with its session name) when there are zero agent records |
| 13 | Start-up: run the independent first calls together (`Promise.all`), draw the sidebar shell first; load on first use what start-up does not need, keeping what it does: **markdown-it** on the first markdown render (`preview.ts` stays: it restores file panels from a saved layout); **remote control's** controller window, channel and wasm glue (the status-bar button stays, and `handleRemoteControlMenu`/`leaveRemoteController` become stubs that answer at once while no controller is loaded); **computer use's** panel contents only — start-up must still read the initial watch state and subscribe to activity and Stop events, so the chip shows before anyone opens the panel and a failed Stop reaches it; the **guide and team intro** UI (the start-up decisions `shouldShowGuide`/`teamIntroAtStart` and all of `setupcheck.ts` stay); the **Progress page** on its first show (its per-snapshot `setAgents` then starts too); the **bot picker** (`catart.ts` stays: the sidebar and header draw face portraits from it); ship only the dockview theme used | Est. tens to low hundreds of ms to first paint; est. −172 KB (14.7%) of the first JS chunk: the bytes of the files that can wait in full, attributed through a source map by `scripts/perf/bundle-attribution.mjs` (computer use counts 0 because its panel shares a file with the chip; an upper bound until a split build is measured: loader glue and shared code stay); est. up to −140 KB CSS: `dockview.css` is 160 KB with every theme and Shifu uses one (how much of the file the other themes are was not measured) | Low | M | `performance.now()` marks in a dev build; perf-baseline `app/dist:largest.js`; the browser tests that hold a start-up call to pin the order (`holdAtStart`, e.g. `app/tests/sleep-idle.test.mjs` "nothing sleeps before the saved task is back on screen") still pass; and with the panel never opened, `app/tests/computer-watch.test.mjs:200` (an acting conversation lights the chip) and `:399` (a hotkey Stop that failed shows on the chip) still pass |
| 14 | `opt-level = "s"` with LTO for the relay and the CLI (not the app); `panic = "abort"` for the app only after an audit of its threads | relay −0.73 MB, CLI −0.51 MB more than row 2 (measured) | Low for `s` (both are I/O-bound); medium for abort | S | perf-baseline; relay latency unchanged in its tests |
| 15 | Raise `ACK_MS` from 5 to 16–50 ms (unless 4 removes acks) | Up to 200 → 20–60 IPC calls/s per busy terminal (from code) | Low: 640 KiB in-flight window is ample | S | flow-control tests |
| 16 | Bound the message text and slots retained by conversation search. Keep a prefix in memory and read later messages on demand. Exited conversations stay searchable. | 16 MiB shared, at most 2 MiB per transcript | More disk reads on long searches | S | `long_conversations_share_one_text_budget_and_stay_searchable` measures retained allocations across concurrent readers |
| 17 | Load AppKit/CoreGraphics/LocalAuthentication only where used (`dlopen` or a helper), so hooks and most CLI commands start without them | est. ~1.8 ms of ~4.7 ms per `shifu` start (the difference measured between two hello-world control binaries, not yet on the CLI itself); est. well under 1% of a core even with busy agents | Low–medium: link-time to run-time lookup for three call sites | S | `scripts/perf/startup.sh <shifu before>` and `<shifu after>`: the CLI's `help` time should drop by about the control binaries' difference |
| 18 | `scrollback: 0` for agent terminals (tmux keeps history: `mouse on`, and tmux draws in the alternate screen); `_serve` waits for a client, the idle deadline or the helper's exit instead of polling `accept` every 50 ms (a plain blocking `accept` would lose the five-minute idle exit and the dead-helper check while no client connects: `src/computer/runtime.rs:334`, `docs/COMPUTER-USE.md:343`; e.g. `poll` on the listener with a timeout to the deadline, plus a thread or kqueue `EVFILT_PROC` for the helper); wasm `opt-level = "z"` | Small (≤ 2 MiB per terminal worst case; 20 wake-ups/s while `_serve` lives; ≤ 50 KB) | Low | S | a wheel turn and the scroll strip still scroll tmux's history; link hover still finds links (`terminal.ts:282`, `:370`); `_serve` with no client after the first exits at five minutes and removes its socket, and exits with the error when the helper is killed |

**Row 16 update, 2026-12-27.** The two-second check for pending questions needs only the appended bytes.
Discarding a whole index to recover its text would make the next check scan the same old lines again. Instead,
search keeps the offset and question state, up to 1,024 ranges per transcript to skip tool output where possible,
and the positions of the latest 32 uncached replies for link lookup. The last range can span gaps. The parser still
filters out tool output. Search reads the original files and writes no index to disk. The sidebar runs one such
request at a time and keeps only the latest waiting query.

The budget covers string and message vector capacities. It excludes those ranges, questions, the read buffer and
other temporary allocations. A warm index over 24 synthetic conversations (144 MiB including tool output)
retained 16,764,665 bytes of messages, down from 75,612,072. Large searches can take longer, especially when
JSON strings need decoding. These figures measure the index alone.

Run the comparison from the repository root on a Mac. The fixture creates 24 files with 96 messages each,
interleaves 32 KiB tool results, measures a vector holding all decoded messages as in the original index and
the actual warm cache, then checks every count and newest snippet. The temporary files are removed on exit.

```sh
scripts/dev/isolated-test.sh cargo test --locked --manifest-path app/src-tauri/Cargo.toml \
  search::tests::measure_search_retention -- --ignored --exact --nocapture
```

## 5. Order of pull requests

Small, separate, each showing `scripts/perf-baseline.sh` (size) or the matching measurement before and after.

1. **Portraits** (row 1). Biggest, safest size win. One PR: a script that regenerates the WebP files from the current
   ones, the regenerated files, screenshots. App −24.9 MB.
2. **Release profile** (row 2). Three `[profile.release]` blocks; note the longer build in `docs/RELEASING.md` if it
   matters for CI time. App −10.5 MB, relay −3.3 MB, CLI −1.2 MB. Its packaged smoke test runs only under a
   separate macOS account or in a VM; checks in Eddie's account use the debug build (section 6, "Running the app").
3. **Animations** (row 3). CSS and `visibility.ts`; the headless scene from section 2.4 as a test that counts style
   recalcs while idle.
4. **Watchers without spawns** (rows 6, 12, 11). `.git/HEAD`, libproc, the sidebar's redraw-on-change.
5. **Hidden means quiet** (rows 9, 10, 5). One "hidden" signal from the page, used by the backend threads and the
   quota probes, but never what notifications depend on; hidden terminals drawn less.
6. **Terminal output without eval** (rows 4, 15, then 7). The largest memory change and the riskiest; after it, the
   agents snapshot the same way. Before starting, confirm the lead on a dev instance (section 7), run as in
   section 6, "Running the app".
7. **Browser Use idle exit** (row 8).
8. **Start-up and bundle** (row 13), then the small ones (14, 16, 17, 18).

1–3 can go in parallel; 4 and 5 touch the same threads and are best done in that order.

## 6. Reproducing the numbers

- Sizes: `scripts/perf-baseline.sh [Shifu.app | binary]` prints `name<TAB>bytes` rows (binary sections, symbols,
  `app/dist` by kind); `ZIP=1` adds the zipped bundle. Compare two builds with
  `diff <(scripts/perf-baseline.sh old.app) <(scripts/perf-baseline.sh new.app)`.
- Running processes: `ps -axo pid,ppid,rss,etime,time,command | grep -iE 'shifu|tmux|WebKit'`,
  `footprint <pid>`, `vmmap -summary <pid>`, `top -l 3 -s 5 -pid <pid> -stats pid,command,cpu,mem`. The app's
  WebContent and GPU processes are the WebKit ones started within a second of `shifu-app`.
- Release-profile matrix: for each variant,
  `CARGO_TARGET_DIR=target/perf-<crate> CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 cargo build --locked --release --manifest-path <Cargo.toml>`; for the app add
  `--features tauri/custom-protocol` after `npm --prefix app run build` (which needs
  `scripts/build-remote-crypto.sh` once).
- Portraits: `scripts/perf/portraits.sh <new out dir>` re-encodes all 288 into a new folder and prints the byte
  totals before and after (all, full portraits, faces). For "both together": in a throwaway `git worktree`, copy that
  folder's files over `app/src/assets/cats/painted`, run `npm --prefix app run build`, then the strip + fat LTO + 1
  CGU app build above, and `scripts/perf-baseline.sh <the shifu-app binary>`; remove the worktree afterwards.
- Dependency counts: `cargo tree --manifest-path <Cargo.toml> -e normal --prefix none | sort -u | wc -l` and
  `cargo tree --manifest-path <Cargo.toml> -d -e normal` for the duplicates.
- Bundle composition and row 13's candidates: `node scripts/perf/bundle-attribution.mjs` (builds `app/` with a source
  map into a temporary folder it removes, prints bytes per package and per file, and for each candidate the bytes that
  can wait and what must stay at start-up). `dockview.css`: `ls -l app/node_modules/dockview/dist/styles/dockview.css` (160,319 bytes).
- Browser Use files on disk: `du -sh ~/Library/Caches/ms-playwright/daemon ~/.shifu/browser/sessions` and
  `ls ~/Library/Caches/ms-playwright/daemon | wc -l`.
- Release-profile matrix in one go, with clean build times: `scripts/perf/release-matrix.sh` (all variants, all
  three binaries, each from an empty target dir; slow).
- Process start and framework loading: `scripts/perf/startup.sh [path/to/shifu]` (builds the two control binaries
  in a temporary folder and times them, and the CLI's `help` if given).
- WebKit delivery benchmark: `d=$(mktemp -d) && swiftc -O scripts/perf/webkit-delivery.swift -o "$d/wd" &&
  "$d/wd" eval 20000` (also `channel`, `pull`; 60000 for the larger rows). It opens no window.
- Headless idle profile: `node scripts/perf/frontend-idle.mjs <running> <total> [noanim]` (usage in the file; the
  table's rows are `0 30`, `10 30`, `30 30`, `10 30 noanim`, `0 30 noanim`). It is
  `app/tests/sleep-idle.test.mjs`'s fake backend plus CDP `Performance.getMetrics`; worth turning into a test in PR 3.
- Spawn counts and timer tables: read from the code at 94e48a2 (file:line above).

### Running the app

None of the numbers above needed the app to run; several verification steps do, and every "dev instance" or
"dev build" run in section 4 means a **debug** build run as below. **Any run that opens a window needs Eddie's OK
first**: he works at this Mac and must not be interrupted, so ask before starting one.

**A packaged (release) build is tested only under a separate macOS account or in a VM, never in Eddie's account.**
A release build keeps the computer-use record, the Stop switch, grants, grant requests and launch records at the
account's real `~/.shifu/computer`, found through the user database whatever `HOME`, the temporary homes or the
bundle id say (`src/computer/record.rs:25`, `fixed_dir()`). The app starts its computer-use watcher at every
launch (`app/src-tauri/src/main.rs:1031`), and with the panel closed it still reads the recent actions, the Stop
state and pending grants from that folder and sends them to the window (`app/src-tauri/src/computerwatch.rs:398`,
`:488`); a `shifu computer` call writes to the live action log even when refused (`src/computer.rs:334`). Leaving
out calls or panels therefore isolates nothing. Row 2's packaged smoke test, and anything else that needs a release
build, follows `docs/RELEASING.md:208` inside that other account or VM.

**Runs in Eddie's account use the debug build** and set, at least:

```sh
t=$(mktemp -d); env -u SHIFU_SOCKET -u TMUX -u TMUX_PANE -u SHIFU_ID \
  HOME="$t/home" SHIFU_HOME="$t/shifu" SHIFU_COMPUTER_HOME="$t/computer" \
  SHIFU_COMPUTER_TEST_FIXED_HOME="$t/computer-fixed" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launchagents" \
  SHIFU_APP_HOME="$t/apphome" SHIFU_APP_SOCKET="shifu-perf-$$" <the debug app>
```

then quit it by PID, kill its tmux server (`tmux -L "shifu-perf-$$" kill-server` from the same shell) and remove
`$t`; use a fresh `$t` for every launch. A temporary `SHIFU_HOME` alone is not enough: the desktop app sets
`SHIFU_HOME` and `SHIFU_SOCKET` itself from `SHIFU_APP_HOME` and `SHIFU_APP_SOCKET`
(`app/src-tauri/src/config.rs:27`); without them it uses `~/.shifu/app` and the `shifu-app` tmux socket, and its
agents watcher delivers queued input to the panes it finds (`app/src-tauri/src/agents.rs:318`).

State kept at a fixed place whatever the environment, and how a debug run in Eddie's account stays off it (from code;
none of this was tried):

| State | Where | How the run avoids it |
|---|---|---|
| Computer-use record, Stop switch, grants, grant requests, launch records | real `~/.shifu/computer` (`record.rs:25`) | debug builds only: `SHIFU_COMPUTER_TEST_FIXED_HOME` (also a temporary `SHIFU_HOME`) moves it; release builds ignore both, which is why a release build is never run in this account |
| Stop hotkey ⌃⌥⌘. | one system-wide shortcut (`computerwatch.rs:547`) | cannot be moved: while the copy runs, the shortcut may reach it instead of the installed app. Tell Eddie before the run; this is part of why it needs his OK |
| Computer Use helper | `$HOME/Applications` (`src/computer/runtime.rs:92`, `app/src-tauri/src/update.rs:251`) | the temporary `HOME`; no `shifu computer install` or helper sync is run |
| Remote relay's launchd job | label `dev.longado.shifu.remote` when its data folder is `$HOME/.shifu/remote` (`remote/src/lifecycle.rs:13`), so a temporary `HOME` alone gives the live job's label | `SHIFU_REMOTE_HOME` outside `$HOME/.shifu/remote` gives a separate label and `SHIFU_REMOTE_LAUNCH_DIR` a separate plist folder; and the remote panel (start, stop, pair, start at login) is not used at all |
| Lid-sleep recovery (login item) and `pmset` | `<bundle id>.power.recovery` in the `gui/<uid>` domain (`app/src-tauri/src/lid.rs:165`); an unbundled debug build falls back to `dev.longado.shifu`, the installed app's id; `pmset` settings are system-wide | the lid setting is not turned on |
| Update check and install | the public feed; install replaces the running bundle (`app/src-tauri/src/update.rs`) | the check only reads; "install" is never pressed |
| Signature sweep of old helpers | stops browser helpers and the remote server on a known signer change (`app/src-tauri/src/stale.rs:174`), recorded in the app home | a fresh `SHIFU_APP_HOME` per launch has no record, so nothing is stopped (`stale.rs:172`); an unbundled debug build skips it |
| Notifications | registered per bundle id | not exercised in a debug run (no `shifu hook` calls); (a packaged build is not run in this account) |
| WebKit storage and caches | `~/Library/{WebKit,Caches}/<bundle id>` | the temporary `HOME` (est.: not checked that WebKit follows `HOME`) |

## 7. Not measured, and what would settle it

- **What exactly holds the 842 MiB.** The benchmark points at per-chunk `eval`; a Web Inspector heap snapshot or
  `vmmap -v` of a *dev* instance (run as in section 6, "Running the app") replaying a recorded agent stream for
  an hour would confirm it. The installed app is 0.4.16 and five days old; how fast it grows on 0.4.21 is unknown.
- **CPU split inside `shifu-app`** between PTY events, the watchers and the main-thread hops: needs a `sample` or
  Instruments profile of a dev instance, run the same way.
- **WebKit's cost of the animations** (WebContent + GPU): measured only in Chromium; on WebKit only the totals above.
- **Real event rates and agents-snapshot sizes**, real start-up timings, and the real cost of the quota probes.
- **The search cache's real size.**
- **The packaged build with the row 2 profile** was only sized, never run. Running it needs a separate macOS
  account or a VM (section 6, "Running the app"); it is not run in Eddie's account.
- Whether `opt-level = "s"` slows anything a person would notice in the relay (expected not; it is I/O-bound).
