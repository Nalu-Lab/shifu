# macOS permissions across updates

[Back to Shifu](../README.md)

macOS remembers folder and privacy permissions (Desktop, Documents, Full Disk Access, Accessibility, Screen Recording, controlling other apps) per **code signature**, not per app name. This page records what went wrong when 0.4.7 changed Shifu's signature, why, and the rules that keep it from happening again. Read it before changing how Shifu is signed, installed or updated, or how it starts background programs.

## What happened (2026-11-29, 0.4.7)

0.4.7 is the first build signed with Apple's Developer ID. Earlier builds used a different certificate under the same bundle id `dev.longado.shifu`. On one Mac that upgraded in place:

- Every chat stopped at "[server exited] / Disconnected", and macOS asked "Shifu would like to access files in your Desktop folder" dozens of times. Clicking Allow did not stop it.
- After that loop was fixed, about 6–7 more one-off prompts appeared: one for each protected area the old build had been granted (Documents, Downloads, cloud drives, network and removable volumes, controlling other apps).

## Why

1. **The signature changed, so every old grant stopped counting.** This was expected and is already in the 0.4.7 notes. On its own it means one prompt per protected area.
2. **Background programs started by the old build kept running after the app was replaced.** macOS charges a program's file access to the app that started it (its "responsible process"). These all still counted as the *old* Shifu:
   - the tmux server that hosts the chats
   - `shifu-remote serve` (runs in its own process group, so it survives the app quitting)
   - Playwright browser daemons started for chats
   - helper servers that agents started from inside chats and never stopped

   Both the old and the new signature kept asking for Desktop access. Each Allow was saved only for whichever signature had asked, so the other one asked again: an endless loop. The in-app updater keeps the tmux server alive on purpose ("agent conversations are not affected"), so it keeps exactly the processes that carry the old identity.
3. **Several copies of the app with the same bundle id were known to macOS.** Install backups and local test builds also used `dev.longado.shifu`, some with the old certificate. `.noindex` folders hide them from Spotlight, but macOS's app registry (LaunchServices) still knows them. Whether this added to the loop wasn't isolated.
4. **Full Disk Access was what had kept Shifu quiet before.** It had been granted to the old signature. Once it no longer matched, each folder asked separately.

**Who is affected:** anyone upgrading from 0.4.6 or earlier to 0.4.7 while chats or the remote server are running. A fresh install, or a later update signed with the same Developer ID, is not affected.

## Check a folder before restarting anything

Choose **Shifu → Check Folder Access** and the affected folder. Confirm to run two checks, one from the app and another through the running local tmux server. Each lists the folder without reporting names, writes and reads a small temporary file, then removes it. macOS may ask for access. No check runs at startup.

- If both pass, check the original file and the agent’s own restrictions. A new test file does not exercise an existing file’s permissions.
- If only the terminal fails, save work, let tasks finish, and send or copy what you typed in the agents' input boxes (it is not kept) before closing all local sessions. Open one local chat and check again. A different startup version is a clue, not proof of a permission problem.
- If the server does not answer, check that a local chat is running. No response does not establish denial.
- If the app cannot list the folder, verify the path and System Settings → Privacy & Security → Files and Folders. A failed write leaves content reading untested.

The session count includes retained sessions. No chat is closed by the check. Older servers may lack a version marker. The installation timestamp is only an estimate in that case.

## How to recover from the signing change (for users)

1. Do what [Upgrading](INSTALL.md#upgrading) lists for older versions, let running work finish, and send or copy what you typed in the agents' own input boxes: it is not kept. Then quit Shifu and **restart the Mac** once. This stops every program the old version started.
2. Open Shifu. Allow each prompt once; each protected area asks only once.
3. Optional, to stop folder prompts altogether: System Settings → Privacy & Security → **Full Disk Access**. Remove the old Shifu entry with −, add Shifu again with +, then choose Quit & Reopen.
4. Accessibility and Screen Recording for Shifu Computer Use: same steps on those two pages.

Chats with a saved agent session resume when you click them. Terminals, and agents Shifu cannot resume (Gemini, Aider, your own CLIs), start anew.

## How other apps handle this

- **Orca** hit the same bug: [stablyai/orca#13921](https://github.com/stablyai/orca/issues/13921).
  - Every channel ships with one bundle id and the same notarized Developer ID signature ([#12007](https://github.com/stablyai/orca/pull/12007)).
  - Daemon sockets and pid records carry the protocol and app version. A daemon from another version is retired once it's idle; while it still holds sessions, the user gets a warning ([#13992](https://github.com/stablyai/orca/pull/13992), [#51160](https://github.com/stablyai/orca/pull/51160), [#52112](https://github.com/stablyai/orca/pull/52112)).
  - The terminal host runs from its own signed copy of the app, so an update can't pull its code away ([#41848](https://github.com/stablyai/orca/pull/41848)).
- **Tutti**: on every launch, the app finds the daemon recorded in its pid file, stops its whole process group with SIGTERM, then SIGKILL after 3 seconds ([tuttidManager.ts](https://github.com/tutti-os/tutti/blob/main/apps/desktop/src/main/daemon/tuttidManager.ts)).
- **T3 Code** has an open issue: its Full Disk Access grant is tied to a per-version path, so every update needs a new approval ([pingdotgg/t3code#17225](https://github.com/pingdotgg/t3code/issues/17225)).
- **Apple:** grants follow the signature's designated requirement. Changing the signing identity has no workaround beyond asking the user once more ([developer forum 785384](https://developer.apple.com/forums/thread/785384)).

## Rules from now on

1. **One signing identity for `dev.longado.shifu`.** Every build given to anyone, including ourselves, is signed with the Developer ID and notarized. Local development or test builds use a different bundle id (for example `dev.longado.shifu.dev`, like the existing `.accept` and `.signtest` builds), so their grants never mix with the real app's.
2. **Don't leave extra `.app` copies with the production bundle id on disk.** Keep install backups as archives (zip), or unregister them with `lsregister -u`.
3. **Background programs must not outlive a build change unnoticed.** On launch, Shifu reads its own signing authority and compares it with the one saved in `~/.shifu/app/signature.json`. When it differs, Shifu stops the browser helpers and the Shifu Computer Use helper left under launchd (agent browser sessions in them end; they start again when next used), restarts the remote server's launchd job, and, if the chats' tmux server predates the change, shows a sidebar notice with the number of chats. "Restart chats" ends the tmux server: work in progress stops, what you typed in the agents' input boxes is lost, and each chat comes back when it is opened. "Not now" hides the notice for that server. When nothing was saved yet (the first launch of a build with this check), the previous signer is unknown, so nothing is stopped: programs older than this install (the app folder's change time) only produce the notice, whose button does the same cleanup. Same-signature updates change nothing.
4. **A release that changes the signature says so in its notes**, including the recovery steps above.
5. **When debugging a permission prompt, check which signature the saved grant belongs to before asking the user to click again.** List every process started before the install time whose parent is launchd, stop them all in one go, and only then ask the user to Allow once.

## Remember Claude Code read access for a working directory

When Claude Code asks to read a file outside the project, right-click the conversation tab or its sidebar row and choose **Remember Read Folder…**. Shifu uses the folder from a pending Claude Read request when available. Otherwise it opens a folder picker. Confirm the working directory and the folder, including its subfolders, before saving.

For the current request, choose Claude’s option to allow reading the folder for this session. New or resumed Claude Code conversations opened from the same working directory receive a read rule. Other working directories do not inherit it. The rule does not grant shell, edit or macOS privacy permissions. Claude’s own restrictions still apply. Use **Agent’s own settings** for scoped access. **No confirmation (full access)** is a separate, broader setting.

To revoke the rule, right-click a Claude Code conversation in that directory and choose **Manage Read Folders… → Forget Folder**. To drop the launch-time rule of conversations that are already running, save work, send or copy what you typed in their input box (it is not kept) and restart them. A missing or replaced folder must be selected again before new or resumed conversations get the rule. A conversation that is already running keeps its rule for the folder's path until it restarts, even if the folder is replaced meanwhile.

Codex handles hook trust separately. With **Agent's own settings**, if **Hooks need review** appears, inspect the commands before deciding whether to trust them. Shifu does not answer for you. Changing the hook command or the path of the Shifu executable may require another review. With **No confirmation (full access)** you have already given every conversation full access, and the hooks are Shifu's own `shifu hook codex <event>` commands, so Shifu starts Codex with a trust record for each of those seven hooks, for that conversation only: Codex runs them without asking and saves nothing. Your own hooks and a project's hooks are not covered and still ask for review. A Codex that records trust differently from Codex 0.177 still asks.
