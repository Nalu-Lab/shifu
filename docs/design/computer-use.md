# Shifu computer use: a Cua-like system, built on `shifu computer`

Eddie asked (2026-12-07) for Shifu's own computer-use system in the spirit of [Cua](https://github.com/trycua/cua):
agents operate native apps and whole desktops, a person can watch and take over, and an optional sandbox keeps
risky work off the real Mac. This is the plan. It starts from `shifu computer` (see [COMPUTER-USE.md](../COMPUTER-USE.md))
and does not duplicate it.

**Boundary.** Websites at the DOM level belong to Nalu Browser (`Nalu-Lab/browser-use`) and `shifu browser`. This
project covers native apps, system dialogs, whole desktops and virtual machines. A browser *window* is in scope
only for what the DOM path cannot reach (native file pickers, permission sheets, the window itself).

## 1. What Cua is today

Read from `trycua/cua` at commit `8c419c0` (2026-12-07). The project has been rebuilt within the last year:
computer-server, the Python Computer and Agent SDKs and Lumier are deprecated, and Cua Cloud ended on
2026-10-18. What ships now:

| Part | What it does | Licence |
|---|---|---|
| Cua Driver (Rust) | Drives apps on the **real host** in the background, about 50 MCP tools: apps/windows, `get_window_state` (accessibility tree + screenshot), click/type/key/scroll/drag/set_value, `zoom`, `run_steps`, recording, a separate agent cursor | MIT |
| Lume (Swift) | macOS and Linux VMs on Apple silicon through Virtualization.framework; images from an Apple IPSW or OCI (`ghcr.io/trycua`); CLI, HTTP API, MCP; native or VNC viewer | MIT |
| cua SDK/CLI + cua-spacesd | `Sandbox` API (screenshot, mouse, keyboard, shell, files); in-guest daemon over gRPC on port 3211 | MIT / FSL-1.1-MIT |
| Cua Spaces app | H.264 viewer (Mac, browser, iOS); people watch or take over with named cursors | FSL-1.1-MIT |
| Cua Bench | OSWorld-Verified, ScreenSpot-Pro and more | MIT |

Ideas worth taking: one observation = tree + screenshot with element tokens; act on the element first and fall back
to pixels, and report `confirmed / unverifiable / suspected_noop` with the next step to try; pixel coordinates in the
*delivered* screenshot, plus `zoom`; a one-use capture ID that ties a pixel click to the screenshot it came from; a
deny-by-default permission manifest the agent cannot widen; a hard refusal to type into macOS password and consent
prompts; per-action recording (before/after screenshot and tree). There is no agent loop in the current SDK: you
bring your own agent, which is what Shifu does already.

Things to avoid: AGPL perception models (OmniParser), telemetry on by default, the default `lume`/`lume` guest
login with SSH open. Limits to plan for: Apple's licence allows two macOS guests per Mac, each about 50 GB of disk
and 8 GB of RAM.

## 2. What `shifu computer` does today

- A signed helper app (`Shifu Computer Use.app`, forked from Orca, MIT) holds Accessibility and Screen Recording.
  A per-call CLI talks to it through a local relay process that keeps snapshots between calls.
- Per **window**: list apps and windows (including offscreen), read the accessibility tree with element indexes,
  screenshot to a file, click (element or window coordinates), set-value, type, paste, key, hotkey, scroll, drag,
  secondary actions. Tree diffs, filters (`--match`, `--role`, `--within`), waits and postconditions
  (`--wait-for*`, `--expect-path`), a verification field on every action.
- **Quiet by default**: background input; foreground only after 10 s of the person being idle, then restored;
  `--background-only`; `computer_foreground: never`. Measured with `scripts/verify-quiet.py`.
- Safety: a blocklist of password managers; no automatic permission clicks; no retries.
- Reached only through the CLI. New Claude/Codex/Kimi sessions get a pointer to `shifu computer guide`.
- It already uses private SkyLight symbols for background input (`BackgroundInputTransport.swift`), as Cua does.

## 3. The gap

| Cua has | Shifu has | Gap |
|---|---|---|
| MCP server any agent can load | CLI only (external agents with a shell can call it, with `--session`) | **MCP-only clients cannot use it, and the image never arrives inline:** the screenshot comes back as a path the agent may never open. |
| Whole-desktop state, all displays | One window at a time | No `get-desktop-state` or display screenshot |
| Screenshot-pixel coordinates, `zoom`, capture IDs | Window points with `scaleX/scaleY` | A pixel click can land on a stale screen |
| Bounded mode: allowed apps, expiry, revoke | Fixed password-manager blocklist | No per-task scope; nothing refuses security/consent prompts in general |
| Per-action recording | JSON receipts, screenshots in `~/.shifu/computer` | No trajectory the person can replay or audit per task |
| Viewer, take-over, named agent cursor | Idle gate, restore | The person cannot see live what an agent is doing to which app, or stop it with one key |
| Sandboxed VMs (Lume) | None | Risky or long jobs always run on the real Mac |
| Benchmarks | `evaluate-tasks.py` (scripted tasks) | No model-driven success rate |

## 4. Plan

Each phase is one to three small pull requests, each with a Codex review whose findings and resolutions are recorded
on the pull request, plus the independent review AGENTS.md asks for.

**Phase 1: MCP server on the existing helper.** `shifu computer mcp` (stdio) exposes the existing commands as tools
(`list_apps`, `list_windows`, `get_window_state`, `click`, `set_value`, `type_text`, `press_key`, `hotkey`, `scroll`,
`drag`, `guide`). Screenshots go back as MCP image content (size-limited), so the model sees them. Same quiet rules,
no new permissions. Each MCP connection gets its own helper session (not the CLI's `default` fallback when
`SHIFU_ID` is unset), so two clients reading the same window never resolve each other's element indexes. Shifu can
then offer it to Claude/Codex/Kimi as a registered MCP server, opt-in per agent.

**Phase 2: Observation.** `get-desktop-state` (frontmost app and windows per display, plus a display screenshot);
element frames in screenshot pixels; `zoom` on a region. A display capture is still a disclosure: it is built with a
ScreenCaptureKit filter that leaves out blocked apps (password managers today, apps outside the task's grant after
phase 3), and it is refused when that exclusion cannot be guaranteed; window metadata follows the same rule. The filter
is include-only from the first release: it lists the windows that may be shown (today: every on-screen window except
blocked apps; with grants: only the granted app instances), so a window that opens after the filter was built cannot
appear. `zoom` follows the same rule. Display screenshots and display-level zoom ship switched off: B builds them,
but they answer `needs_grants` until PR D turns them on, limited to the granted apps. Until then
`get-desktop-state` returns the display and window list without pixels, and window-level capture and zoom work as
today. A
coordinate click carries the capture ID of the screenshot it came from; the ID expires, and just before dispatch the
helper checks that the target window and the region around the point still match the capture (no new window or sheet
on top). "On top" is decided from the real window stacking order (WindowServer's list), not from the filtered image,
so a blocked window covering the point is caught even though it is invisible in the screenshot; when the stacking
cannot be read, the action is refused. On a mismatch it asks for a fresh observation instead of clicking. A coordinate scroll gets the same capture and stacking check as a click, and so does an element action whenever the
helper falls back to pixels (an element without the needed accessibility action is clicked or scrolled at its
centre): the element's window identity and the stacking order at that point are checked first. A drag checks both endpoints before
mouse-down and the destination again before mouse-up. A drag cannot be undone safely (a slider commits while it
moves, and any release can drop something), so on a mismatch it stops moving, releases where it is, and reports
`stale_capture` with `effect: "unknown"` and recovery `observe`; it never claims the item went back.

**Phase 3: Limits and record.** A per-task grant: allowed apps (bundle IDs), foreground yes/no, expiry, written by
the person (or approved by them) and not widenable by the agent; `shifu computer revoke`. A grant is not looked up by
the session name, which the caller chooses (`SHIFU_ID` or `--session`). It is bound to an identity the caller cannot
pick: a grant token Shifu hands to the conversation's process when it launches it, checked by the relay on every CLI
and MCP request, with revocation checked on each request too. A caller without a token gets the person's default
policy. Until grants ship that is today's behaviour; once they ship (PR D), a caller without a valid token (missing,
expired or revoked, through the CLI or MCP alike) can only run `guide`, `capabilities`, `doctor`, `stop-all`, `resume` (which always asks macOS to confirm the owner; called from an agent conversation or its child processes,
it is refused before any dialog opens, the way `shifu sign` tells them apart)
and ask for a grant:
no app list, window titles, trees, screenshots or zoom. A child process that loses its token therefore sees nothing.
There is no compatibility switch: an agent outside Shifu asks for a grant like any other. `shifu computer request`
makes a fresh token, keeps it for the caller and puts only its hash in the request; the person's approval binds the
grant to that hash. Asking again never widens an existing grant; it is a new request the person sees. Refuse input to security and
consent prompts (SecurityAgent, UserNotificationCenter, System Settings privacy panes) the way password managers are
refused today. Refuse input into secure text fields and authentication sheets inside any app, decided on the
element that would actually receive it, for every route: indexed and unindexed typing, `set-value`, paste and
printable keys. Refuse input to Shifu itself (the desktop app and the helper), so an agent cannot press Approve,
Resume or anything else in Shifu's own windows by element, coordinate or key. A per-task action log: one record per
action, shown in the task's record. It keeps only screenshots the caller was already allowed to receive (no extra
capture), none for refusals and none for text entry (`type-text`, `paste-text`, `set-value`, a `press-key` of a
printable key, and a `hotkey` that pastes, such as Cmd+V; their summaries name no keys or text); the tree diff is not
stored, since it can hold typed values. `shifu computer permissions` (which opens the helper's permission window) is
refused while stopped and, after PR D, needs the owner confirmed by macOS; the readiness panel in the desktop app
stays the person's way in. This is the "per-task, revocable, recorded authorisation" item of `docs/POSITIONING.md` applied to
computer use.

**Phase 4: Watch and stop.** In the desktop app: a small indicator naming which conversation is acting on which app,
the live action log, and a Stop button plus a global hotkey that revokes all grants at once. The agent pauses (does not
send the next action) while the person is typing into the same app. No video stream on the host: the person is
already looking at the screen.

**Phase 5: Optional macOS sandbox VM.** `shifu computer vm create|start|stop|view` driving **Lume** as an optional
install (MIT; we do not maintain Virtualization.framework code). The image is built from Apple's own IPSW, which is
free; no OCI images from third parties. Inside the guest: the same `Shifu Computer Use` helper and `shifu` CLI,
reached over SSH with a per-VM key (no default password). Then every command takes `--target vm:<name>`, and the
MCP server can be pointed at a VM. The person grants Accessibility and Screen Recording inside the guest once, in
Lume's viewer window, which is also the watch/take-over view. Linux guests come later, if wanted.

**Phase 6: Measure.** Extend `evaluate-tasks.py` with model-driven runs in the VM, so we can report an agent success
rate on our own tasks; OSWorld through cua-bench only if a public number becomes useful.

**Not doing:** our own agent loop or grounding model (Claude/Codex are the agents), cloud sandboxes, AGPL models,
Windows, website DOM work.

## 5. Risks

- `docs/POSITIONING.md` (uncommitted, 2026-11-26) suggests pausing new peripheral capabilities, Computer Use
  included, until task contracts, install leases, per-task grants and an event log exist. Phase 3 overlaps with the
  grants item; phases 1, 2 and 4 are small additions to an existing capability; phase 5 is the new capability.
- Private SkyLight calls can break on a macOS update; this is true today and Cua has the same exposure.
- VMs cost disk and memory, and Apple allows two macOS guests per Mac.
- Granting permissions inside a VM needs the person once per VM; there is no way around TCC without MDM.

## 6. Decision

Eddie, 2026-12-07: start phases 1 to 4 on the real Mac now; the VM (phase 5) comes later. Make the watch view look
good, with some particle effects: enough to be fun to watch, not so many that they distract.

### Pull requests

| PR | Phase | What |
|---|---|---|
| A | 1 | `shifu computer mcp` |
| B | 2 | `get-desktop-state`, screenshot-pixel frames, `zoom`, capture-ID check |
| C | 3 | Action record, stop switch, refusal of security and consent prompts, secure fields and Shifu's own windows |
| D | 3 | Grants: an agent asks, the person approves in the app; tokens; revoke |
| E | 4 | Watch panel in the desktop app (live activity, record, Stop, approvals), with particles |
| F | 4 | Agent cursor on screen: a click-through overlay drawn by the helper, with a particle burst where it acts |
| G | 4 | Pause while the person types: just before dispatch, a screen-changing action aimed at the app the person is typing in (keyboard input in the last few seconds) waits, like the idle gate, and is refused as `user_active` if they keep typing |

A, B and C start together; G after C; D after C and merged only together with or after E's approval cards, so
no release requires grants that nobody can approve; E after C (it reads C's files) and gains approvals after D; F after B and C
(it reads C's `overlay` setting).

### Files shared between the relay and the desktop app

Shifu's rule is "files are the interface". All of these live at the fixed place described in the first bullet (never
`SHIFU_COMPUTER_HOME`), are private to the user, and are written atomically (write a temporary file, then rename).

- `actions/<YYYY-MM-DD>.jsonl` (the one file here that is appended to, not replaced: each line is one `write` with
  `O_APPEND` under an exclusive `flock` on `actions.lock`, so lines from several relays never mix or get lost): the
  relay appends one line per request that changes the screen (and per refusal):
  `{"v":1,"id","at","conversation","task","app","bundleId","windowId","kind","summary","ok","verification",
  "verificationReason","point":{"x","y","display"}|null,"before","after","error"}`. `before` and `after` are
  screenshot file names in `actions/shots/`, or null (always null for refusals and text entry). `verification`,
  `verificationReason` and `error` are copied through an allowlist (status, the helper's reason code, error code);
  never the expected or read-back values, previews or messages that can quote them. `summary` is short text for people (`click "Save"`), never typed text: `type-text`
  records only the length. Reads are not recorded. Files older than 14 days are deleted by the relay.
  The desktop app appends one line per answer the person gives to a request for apps (#406), once it has taken effect:
  `{"v":1,"id","at","conversation","kind":"approved"|"denied","answeredBy":"app","apps":[{"bundleId","name"}],
  "foreground","menubar","durationSeconds"}`, never the launch token, its hash or the reason. It is not an action:
  whoever reads the file tells the two apart by `kind`.
- `control.json`, `grants/`, `grant-requests/` and `actions/` live at one fixed place, `~/.shifu/computer/` under the user's home
  directory as the system reports it (not `$HOME`, not `SHIFU_COMPUTER_HOME`), so every relay driving the real Mac
  sees the same Stop and policy and writes to the one record the panel reads, whatever computer home its caller chose.
  Only test builds may point them elsewhere.
- `control.json`: `{"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":0,"overlay":false}`. Written by the desktop app or by
  `shifu computer stop-all` / `resume`. While `stopped` is true, the relay refuses every request that changes the
  screen with `computer_stopped`, and every read that would touch the foreground (`--restore-window`,
  `--foreground-fallback`); plain background reads still work. The check runs just before dispatch, after any idle
  wait, so a request queued before Stop is refused too. Every Stop increases `stopGeneration`; the CLI or MCP server reads
  the generation when the request starts (before any idle wait), sends it with every sub-request, and the relay refuses
  any sub-request whose generation is no longer current, so Stop then Resume during a wait still cancels it. Inside the helper, an action made of repeated steps (a scroll of
several pages, a drag's moves) checks for cancellation between steps and releases any held button or modifier
before it stops. The rule
  is applied to what the helper will actually do, not to flag names: `restoreWindow`, `briefForeground` (the fallback
  read), `keepForeground` and the clipboard all count as touching the foreground. Grants are checked the same way, just
  before each dispatch, so a grant that expired or was revoked while a request waited stops it. Every
  read-modify-write of `control.json`, by the app or the CLI, holds an exclusive lock (`control.lock`, `flock`), so a
  stale copy can never clear a Stop or roll back the generation. Stop also revokes every grant for good (`revokedAt` is set);
  Resume does not bring grants back, so each task asks again. Anyone may stop. Only the person resumes: the button in
  the desktop app, or `shifu computer resume`, which asks macOS to confirm the owner (as `shifu sign` does).
  `overlay` turns the agent cursor (PR F) on or off; only `true` turns it on, and a missing key means off.
- `grants/<conversation>.json` (PR D): `{"v":1,"conversation","task","tokenSha256","apps":[bundle IDs],
  "foreground":bool,"expiresAt","approvedAt","revokedAt","generation"}`. `generation` is the `stopGeneration` when the
  person approved it, written under the same `control.lock`; a grant is valid only while it equals the current
  generation, so every Stop voids every older grant even if marking the files is interrupted. `grant-requests/<id>.json`: what an agent asked for and
  why; the app shows it as a card and writes the grant when the person approves, in the app only (input to Shifu's
  windows is refused, above). There is no command that writes a grant. A same-user process could still write the file; the guard is against a mistaken agent, not a hostile one.

### What the watch view looks like (PR E, F)

- **Button** (#406; until then a chip that was there only while it had something to say): one element that stays in the
  window's top-right corner on every screen. It lies over whichever row is on top: the team bar, left of the bar's own
  two buttons; without a bar the tab strip of the group in the corner, left of its Split and +; the corner itself when
  no tab is open, or when a conversation's drawer covers that strip; the corner over the Progress page. The row leaves
  it room, and it grows to the left, so nothing beside it moves (`app/src/watchspot.ts`). It is an icon while nothing
  happens. While any conversation of the task on screen has acted in the last few seconds (of any task, with none on
  screen): a small glowing orb, the conversation's name and the app it is acting on. The orb gives off a few slow motes
  (a canvas, at most about 20 particles, `requestAnimationFrame` only while visible, none when the system asks for
  reduced motion). It also says that requests wait, that computer use is stopped, and that a Stop failed. Its words
  give way before the row's tabs do, the app's name first, down to the orb alone; a waiting request and a failed Stop
  leave the tabs only room for one. A click opens the panel, another closes it. The panel has two more ways in: a
  Computer item in the app menu and in the task's menu, with a badge while a grant request waits or Stop is on.
- **Panel**: the action record as a timeline with before/after thumbnails, newest first, grouped by conversation, with
  what the person approved and denied among the actions; approval cards (PR D); a large Stop button. A press on Approve
  or Deny answers only the request it began on, by the rules of the Waiting rows (`app/src/onetap.ts`). It answers
  nothing when the cards moved meanwhile or less than 600 ms before (coming into view counts as moving); nor does the
  second click of a double click. Stop sends a short burst of particles inward and the button turns grey until Resume.
  A global hotkey (Control-Option-Command-period) does the same from anywhere.
- **Agent cursor (PR F)**: a transparent, click-through, non-activating panel above other windows, drawn by the
  helper. It shows a soft ring that glides to each action's point and a small spark burst on click, then fades out
  within a second. It never takes focus or moves the real pointer, and screenshots leave it out. Off by default
  (Eddie, 2026-12-07): the panel's switch turns it on (`overlay: true`).

## 7. Review record

Codex review (`codex review --base origin/main`, codex-cli 0.174.0-alpha.17) of commit `330f622`:

| Finding | Resolution |
|---|---|
| P1: a display screenshot can leak a blocked app's window | Phase 2: capture through a filter that leaves out blocked and ungranted apps; refuse when that cannot be guaranteed |
| P2: grants keyed by the caller-chosen session name can be spoofed | Phase 3: grants bound to a launch-time token checked by the relay on each request |
| P3: MCP clients would share the `default` session | Phase 1: one helper session per MCP connection |
| P3: a capture ID does not stop a click on a changed screen | Phase 2: check window and region against the capture before dispatch |
| P3: external agents can already use the CLI | Gap table corrected: the gap is MCP-only clients and inline images |

Independent review (fresh Codex session) of `812dec7`: 5 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| Tokenless callers keep today's power after grants ship | Phase 3: once grants ship, no valid token means read-only and background-only |
| An agent could click Approve or Resume in Shifu | Phase 3: input to Shifu's own windows is refused; resume needs the owner confirmed by macOS |
| Stopped reads could still take the foreground | `control.json`: foreground reads refused while stopped, checked just before dispatch |
| Resume could revive old grants | Stop revokes grants for good; Resume does not restore them |
| Drag endpoints are not checked | Phase 2: both endpoints checked; drag cancelled back to the start if the destination changes |
| Tree diff in the record could hold typed values (non-blocking) | The record keeps screenshots only, no tree diff |

Second independent review (fresh Codex session) of `3926e16`: 5 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| Tokenless read scope undefined | Phase 3: tokenless callers get guide, capabilities, doctor and grant requests only; old behaviour is the person's opt-in |
| A relay with another computer home ignores Stop | `control.json` and `grants/` at one fixed place for every relay |
| `shifu computer permissions` bypasses Stop | Phase 3: refused while stopped; owner confirmation after PR D |
| Releasing a drag at its start can still change things | Phase 2: stop, release in place, report `effect: unknown` |
| Record screenshots can leak refused windows or typed text | No images for refusals or text entry; only images the caller already received |
| F also needs C's `overlay` (non-blocking) | Dependency added |

Third independent review (fresh Codex session) of `7cd417f`: 4 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| Tokenless opt-in in a caller-chosen settings file | Moved to `control.json` at the fixed place |
| A blocked window over the target is invisible in a filtered image | Phase 2: cover check uses the real stacking order; refused when unreadable |
| Stop then Resume during an idle wait | `stopGeneration` in `control.json`; a request from an earlier generation is refused |
| Records from another computer home miss the panel | `actions/` moved to the fixed place too |
| `stop-all` missing from the tokenless list (non-blocking) | Added |

Fourth independent review (fresh Codex session) of `158fec8`: 4 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| Generation sampled at the relay misses a wait in the CLI | Read when the request starts, sent with every sub-request |
| Fallback read reaches the helper as `briefForeground` | The rule applies to the helper's effective operation |
| App and CLI writes to `control.json` can lose a Stop | Exclusive `flock` around every read-modify-write |
| Grant expiry or revocation while a request waits | Grants re-checked just before each dispatch |
| `grant-requests/` location (non-blocking) | Added to the fixed place |

Fifth independent review (fresh Codex session) of `9383599`: 3 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| An interrupted Stop can leave an old grant usable after Resume | Grants carry the generation they were approved in and are valid only in that generation |
| An app launched after the exclusion filter is built can appear | Granted callers get include-only captures (and zoom) |
| `press-key` and paste hotkeys enter text too | Counted as text entry: no images, keys not named |
| The opening paragraph still named `SHIFU_COMPUTER_HOME` (non-blocking) | Fixed |

Sixth independent review (fresh Codex session) of `9dab6d3`: 3 blocking, 2 non-blocking.

| Finding | Resolution |
|---|---|
| `verification` can carry the typed value into the record | Allowlist of status, scope and error code only |
| `"tokenless": "full"` lets a restricted task drop its token | Removed; outside agents ask for a grant bound to a token they generate |
| Coordinate scrolls skip the capture check | Same check as clicks |
| Concurrent appends (non-blocking) | `O_APPEND` under `flock` on `actions.lock` |
| Nobody owned "pause while the person types" (non-blocking) | New PR G |

Seventh independent review (fresh Codex session) of `e23457f`: 4 blocking, 1 non-blocking.

| Finding | Resolution |
|---|---|
| Exclude-based capture races with a newly launched blocked app before grants ship | Include-only window list from the first release, `zoom` too |
| Element actions can fall back to pixels without the capture check | Same identity and stacking check on every pixel fallback |
| Stop does not interrupt a multi-step native action | Cancellation checked between steps; held buttons and modifiers released |
| Secure fields inside a granted app | Refused on the effective element, every input route (PR C) |
| Owner of Shifu self-protection (non-blocking) | PR C |

Further rounds of review on this document check it as a plan; implementation detail is checked in each pull
request's own review.

Eighth independent review (fresh Codex session, asked to judge the document as a plan) of `b23eeb1`: 1 blocking,
2 non-blocking.

| Finding | Resolution |
|---|---|
| Display capture before grants shows unrelated windows | Same reach as today's per-window capture, which is noted; off with `computer_foreground: never`; limited to granted apps from PR D |
| Panel only reachable through the activity chip (non-blocking) | Permanent Computer menu item with a badge for waiting requests and Stop |
| CLI `resume` after Stop has no token (non-blocking) | `resume` is in the tokenless list; it always asks macOS to confirm the owner |

Ninth independent review (fresh Codex session, judging the plan) of `b6b93ad`: 1 blocking, 2 non-blocking.

| Finding | Resolution |
|---|---|
| A caller-chosen setting cannot reliably switch display capture off | Display screenshots and display zoom are off until PR D enforces grants |
| `resume` from an agent should be refused before a dialog (non-blocking) | Refused for agent conversations and their children, as `shifu sign` does |
| D without E would require grants nobody can approve (non-blocking) | D merges only with or after E's approval cards |
