# Adding a coding agent to Shifu

[Back to Shifu](../README.md) · [简体中文](AGENTS.zh-CN.md)

Most of the work of adding a coding-agent CLI is one row in Shifu's agent table. The row defines the agent's name, how Shifu finds it, how it starts or resumes a conversation, and how it reports status. Before the table, each integration needed changes in five or six places across the `match` expressions in `agent.rs`, `launch.rs`, and `clis.rs`. opencode and Pi were the first integrations added through the table.

## The agent table

`AGENTS` in [src/agents_spec.rs](../src/agents_spec.rs) is a Rust constant. The compiler checks its types and Shifu reads no additional file at runtime. The new-conversation picker follows table order. The first installed agent is the default for a new user.

| Field | Purpose | Example |
|---|---|---|
| `id` | Identifier used by the app and by `shifu hook <id> <event>`. For agents with hooks, this is the kind name in the conversation record. | `opencode` |
| `kind` | Shifu's corresponding `Kind` value. A plain CLI uses `Kind::Other` and has no status hooks. | `Kind::Pi` |
| `commands` | Command names that select this agent. The first names the program for a direct launch. | `["kimi", "kimi-cli"]` |
| `detect` | Executables Shifu looks for on `PATH`, in order. Detection checks the files without running them. | `["agy", "antigravity"]` |
| `label`, `install_url` | Display name and installation guide linked from the list of agents that are not installed. | |
| `install_command`, `login_command` | Installation and sign-in commands shown when the process exits immediately after launch. If no command is available, the panel offers the installation link. See `launch_failure.rs`. | `Some("codex login")` |
| `bypass_args`, `own_args` | Arguments for the **No confirmation** and **Agent's own settings** permission modes, respectively. | `["--yolo"]` |
| `bypass_env` | Environment variables set for **No confirmation**. Antigravity uses one to configure its permission hook. | `SHIFU_ANTIGRAVITY_BYPASS=1` |
| `model_args`, `effort_args` | Argument templates for the model and reasoning effort. Shifu fills in `{model}` and `{effort}`. | `["-m", "{model}"]` |
| `resume_by_id`, `resume_latest` | Arguments to restore a saved session ID, or to resume when there is no ID. An empty fallback starts a fresh session. | `["--session", "{id}"]` / `["--continue"]` |
| `extra` | When `true`, the agent appears only if installed. Built-in plain agents such as Aider use this setting. | `true` |
| `hooks` | Status integration type. | `ClaudeSettings`, `Codex`, `KimiConfig`, `AntigravityHooksJson`, `PiExtension`, `OpencodePlugin`, `None` |
| `launch` | `Direct` assembles `<program> [hook args] [permission args] [model args] [resume args]`. `Shifu` calls Shifu's own launcher. `Bespoke` uses agent-specific code. | `shifu stepfun`, `shifu qwen` |

Three parts of Shifu read these rows.

- `Kind::of_command` maps a command name to its kind.
- `clis::detect` finds installed agents, then adds the user's entries from `agents.json`. StepFun also checks its Pi runtime. Qwen also recognizes `SHIFU_QWEN_BIN`.
- `launch::model_flags`, `agent_command`, and `resume_command` build launch and resume commands.

Unit tests compare the exact launch and resume commands for existing agents. Moving these agents into the table preserved the command strings.

## Code outside the table

- **Codex resume.** `launch.rs` builds `codex resume <overrides> <bypass> <model> <id|--last>`. The order matters for hook trust records. In Bypass mode the overrides end with one more, `hooks.state={...}`, holding the trust record Codex would save if the person approved each of Shifu's seven hooks (`launch::codex_trust_override`), and `<bypass>` is `--dangerously-bypass-approvals-and-sandbox`. Tests check the Codex row against the command builder and the hashes against the ones Codex 0.177.4 reports for these hooks.
- **Writing hook configuration.** `commands::write_claude_hooks` branches on kind. Claude and CodeBuddy use settings files. Kimi and Antigravity update the user's configuration. Shifu writes the opencode plugin and Pi extension under `SHIFU_HOME`. This dispatch could use the `hooks` field.
- **Hook ownership.** `hook::foreign_caller` restricts antigravity, stepfun, qwen, opencode, and pi to their own records. This list could become a table field.
- **Status display.** `Agent::effective_status` and `initial_tab_status` handle agent-specific status behavior, including Antigravity and Codex.
- **Desktop lists.** `app/src/models.ts` maintains its own `AGENTS`, `vendoricons.ts` holds vendor marks, and `sidebar.ts` defines `KIND_NAMES` and `MARKED`. The app could take names and order from `clis_detect`. Model discovery lives in `app/src-tauri/src/models.rs`.
- **Other integrations.** Quotas, usage, autopilot, transcript search, and guide injection have separate implementations for selected agents such as Claude, Codex, and Kimi.

## opencode

Shifu's integration was verified with `opencode-ai` 1.19.6.

On each launch, Shifu writes its current executable path into the status plugin at `SHIFU_HOME/opencode/shifu-status.js`. It starts opencode with `OPENCODE_CONFIG_CONTENT='{"plugin":["<path to that file>"]}'`. In the verified version, opencode loads global configuration, `OPENCODE_CONFIG`, project configuration, and the `.opencode` directory, then merges `OPENCODE_CONFIG_CONTENT`. The plugin list is appended. The user's providers, models, and plugins remain available, and Shifu leaves `~/.config/opencode` and the project's `.opencode/` untouched.

| opencode event | What Shifu records |
|---|---|
| Plugin initialization | `SessionStart`, initially idle. |
| `session.created` for the main session | `SessionStart` with the session ID. |
| `session.status` becomes busy | `UserPromptSubmit`, indicating work in progress. |
| `session.idle` | `Stop` with the last assistant reply. A reply ending in a question appears as a question for the user. |
| `permission.asked` / `permission.replied` | `PermissionRequest` shows the permission name and command while waiting for approval. The reply sends `PermissionResult`. |
| `question.asked` / `question.replied` | The question tool opens or closes its request for an answer. |
| `session.error` | An abort sends `Interrupt`. Other errors send `Stop` with `Error: …`. |

Events from child sessions with a `parentID` are ignored.

- **Resume and model.** Shifu passes `--session <id>` when it has a saved ID and `--continue` otherwise. It sets the model with `-m provider/model`. The app runs `opencode models` to list the choices.
- **Permissions.** **No confirmation** adds `--auto`, which approves permissions except those the user has explicitly set to `deny`. **Agent's own settings** adds no flags. To make the verified version of opencode ask before running Bash, set `"permission": {"bash": "ask"}` in its configuration.
- **Configuration details.** If you set `OPENCODE_CONFIG_CONTENT` yourself, Shifu replaces that variable for conversations it starts, so permission rules kept in it (`ask`, `deny`) no longer apply: put them in opencode's configuration file. opencode itself can install `@opencode-ai/plugin` in `~/.config/opencode`, creating `node_modules` and `package.json` even when launched directly. Its `--pure` option disables external plugins, including the Shifu status plugin.

## Pi

Shifu's integration was verified with `@mariozechner/pi-coding-agent` 0.73.1 and its `pi` executable.

- **Launch.** Shifu uses the installed `pi`, its providers, settings, and extensions. It adds `--extension SHIFU_HOME/pi/shifu-status.mjs` and leaves `PI_CODING_AGENT_DIR` and extension discovery alone. It does not pass `--no-extensions`.
- **Status.** The extension follows the same events as StepFun's. `session_start` sends `SessionStart` with Pi's `reason` as `source` (a session picked with `/resume` or forked counts as one with history), `agent_start` sends `UserPromptSubmit`, and `agent_end` sends `Stop` with the last reply or error. A shutdown with `reason: quit` sends `SessionEnd`. The extension also treats a shutdown with no reason as a quit. When `/new` or `/resume` switches sessions, it follows the new session file.
- **Resume and model.** The reported session ID is the path to the session file. Shifu resumes with `--session <file>` or, without a saved path, `--continue`. It uses `--model provider/model` and the `--thinking` effort option. The app runs `pi --offline --list-models` to list models for which credentials are available.
- **Permissions.** Pi has no approval prompt. Both Shifu permission modes produce the same launch command.

## Status ownership in opencode and Pi

Both integrations report only when `SHIFU_ID` is set. Running either CLI outside Shifu normally leaves these integrations unloaded.

An agent can start opencode, Pi, or StepFun from its own shell tool. The child process inherits `SHIFU_ID`. On first load the integration sets `SHIFU_STATUS_OWNER` to its process ID. A child that finds a different owner's PID skips reporting, preserving the parent session's ID.

The `shifu hook opencode …` and `shifu hook pi …` commands only update records of the matching kind. For example, starting opencode from Claude leaves the Claude conversation's status intact. This check lives in `hook::foreign_caller`.

## Plain agents and user-defined CLIs

A plain agent uses `Kind::Other` and `Hooks::None`. Shifu detects and launches it, and the sidebar shows it as running while its pane is live. After exit, **Resume** reruns its command. There is no session ID or `--continue` argument. Shifu does not pass permission, model, or effort flags for these agents. No bypass flag for these entries was verified against a real installation.

Built-in entries with `extra: true` appear only when installed. They can be selected in the new-task picker and the **+** menu, or used as the default during onboarding. They are omitted from the list of missing agents and the readiness checklist. The command names below were checked against npm, PyPI, Homebrew, and vendor installation pages on 2026-11-27.

| Display name | Command | Source checked |
|---|---|---|
| Aider | `aider` | PyPI `aider-chat` 0.86.2 and aider.chat/docs/install.html. |
| Goose | `goose` | Homebrew `block-goose-cli` 1.61.1 and goose-docs.ai. The unrelated `goose` database migration tool provides the same executable name and also appears as Goose. |
| Amp | `amp` | npm `@sourcegraph/amp` and ampcode.com/docs. |
| Cursor CLI | `cursor-agent` | cursor.com/install provides both `agent` and `cursor-agent`. The Homebrew `cursor-cli` cask provides only `cursor-agent`. Shifu checks the specific name to avoid matching unrelated programs called `agent`. |
| Factory Droid | `droid` | npm `@factory/cli` 1.23.0 and docs.factory.com/droid-cli/quickstart. |
| GitHub Copilot CLI | `copilot` | npm `@github/copilot` 1.0.117 and the Copilot CLI installation page on docs.github.com. |
| Crush | `crush` | npm `@charmland/crush` 0.104.0 and github.com/charmbracelet/crush. |

Gemini CLI is a plain agent in the core list (`extra: false`). The picker lists it as missing when it is not installed.

### Adding your own CLI

Create `<SHIFU_HOME>/agents.json`. The desktop app uses `~/.shifu/app/agents.json` and the terminal workbench uses `~/.shifu/agents.json`. The parser is in [src/user_agents.rs](../src/user_agents.rs).

```json
[{"id": "mybot", "label": "My Bot", "command": "mybot", "args": ["--foo"], "install_url": "https://example.com/mybot"}]
```

- Each entry needs `id` and `command`. The label defaults to the ID. `args` and `install_url` are optional.
- Use up to 40 ASCII letters, digits, or characters from `._+-` for the ID. An ID cannot begin with a hyphen or reuse a built-in ID, command name, or detection alias. Shifu also reserves `terminal`, `other`, and `shifu`. For duplicate IDs in the file, the first valid entry wins.
- `command` is an executable name on `PATH` or an absolute path. Put arguments in `args` instead of supplying a shell command. Shifu shell-quotes each word when launching it. An `install_url` must start with `https://` or `http://`.
- Invalid entries are skipped individually. An unreadable file or invalid JSON leaves built-in agents available. `shifu agents` prints the reason for each warning. The app writes warnings to its log.
- Shifu rereads the file during detection and at launch. A conversation record stores the configured ID as its command, for example `kind: other`, `command: mybot`. Resuming uses the entry's current `command` and `args`. If you remove the entry, Shifu tries the ID itself as the command name. If it cannot find that executable, the launch-failure panel explains why.
- The launch-failure panel in `launch_failure.rs` uses the entry's `label` and `install_url`. User-defined entries have no installation command.

## Inspecting agents with `shifu agents [--json]`

The command prints one row per agent. Each row includes its display name, executable path or `not installed`, sign-in state (`yes`, `no`, or `unknown`), and hook type or `none`. Sign-in detection is available for Claude, Codex, and Gemini CLI. The source column distinguishes built-in agents with hooks (`built-in`), built-in plain agents (`plain`), and user-defined agents (`agents.json`). The last line names the configuration file, and invalid-entry warnings go to stderr.

To find executables, Shifu queries the login shell with a ten-second timeout, using the app's saved `shell-path` if the query fails. It also searches the current `PATH` and common installation directories. Detection checks files without launching the programs. With `SHIFU_HOME` unset, this command uses the desktop app's `~/.shifu/app`. The JSON object contains `agents`, `agents_json`, and `warnings`. Entries in `agents` have the same shape as the app's `clis_detect` result.

## Deferred integration for zcode

A built-in row for zcode is deferred until documentation or source code establishes how to attach status hooks or a plugin and how to resume a session by ID. In the meantime, you can add it to `agents.json` as a plain agent.

## Integration test record from 2026-11-23

The original integration tests ran real opencode 1.19.6 and Pi 0.73.1 with isolated `HOME`, `XDG_*`, and `SHIFU_HOME` directories and a private tmux socket. A local OpenAI-compatible endpoint on `127.0.0.1` streamed replies. One reply requested a Bash tool call.

- **opencode.** Launch reported idle. A prompt moved the session to working, then completed with the last reply. A reply ending in a question appeared as a question for the user. Under **Agent's own settings**, the user's `bash: ask` rule displayed the approval request for `bash: echo shifu-mock`. Approving it completed the turn. After exit, `shifu resume` restored the same session ID and the mock endpoint received the full conversation history. **No confirmation** allowed the same Bash call without a prompt. A nested `opencode run` left the parent session intact.
- **Pi.** The user's existing extension loaded. Shifu recorded the session file at startup, then showed idle, working, completion, and a question for the user. `/quit` marked the session exited. `shifu resume` used `--session <file>` to restore the original conversation.
- The run left the real `~/.config/opencode`, `~/.local/share/opencode`, `~/.pi`, and `~/.shifu` untouched.
