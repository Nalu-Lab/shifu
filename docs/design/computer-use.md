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
| MCP server any agent can load | CLI only | **Agents outside Shifu, and models that need the image inline, cannot use it.** The screenshot comes back as a path the agent may never open. |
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
same session isolation; no new permissions. Shifu can then offer it to Claude/Codex/Kimi as a registered MCP server,
opt-in per agent.

**Phase 2: Observation.** `get-desktop-state` (frontmost app and windows per display, plus a display screenshot,
read-only); element frames in screenshot pixels; `zoom` on a region; a capture ID that a coordinate click must carry
and that expires, so a click from an old screenshot is refused.

**Phase 3: Limits and record.** A per-task grant: allowed apps (bundle IDs), foreground yes/no, expiry, written by
the person (or approved by them) and not widenable by the agent; `shifu computer revoke`. Refuse input to security and
consent prompts (SecurityAgent, UserNotificationCenter, System Settings privacy panes) the way password managers are
refused today. A per-task action log: one record per action with the before/after screenshot and tree diff, shown in
the task's record. This is the "per-task, revocable, recorded authorisation" item of `docs/POSITIONING.md` applied to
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

## 6. Decision needed

Start with phases 1 to 4 on the real Mac (MCP server, desktop observation, per-task limits and record, watch and
stop) and add the Lume VM as phase 5, even though POSITIONING.md suggested pausing new capabilities?
