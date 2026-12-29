# Resuming a saved conversation

The rule: a message for a sleeping conversation arrives once that conversation is back, whoever sent it and however long the start takes, exactly once and only in the original conversation. A program that exits at once leaves it asleep and retryable.

Opening a sleeping conversation and delivering a message are separate operations. Opening the conversation must not add a turn. A user can read the old answer while an unsent draft or an approval still prevents the queue from writing.

## Glossary · 中英术语表

| 中文 | English | What Shifu can verify |
| --- | --- | --- |
| 睡着 | Asleep | Shifu stopped the process after the idle checks. The conversation still has a saved session ID. |
| 接回原对话 | Resume Original Conversation | Check the selected task, member, agent kind, folder and native session ID. Reuse a matching live member or start the saved session. This command cannot start a blank session or select the latest one. |
| 尚未确认接回 | Resume unconfirmed | A process may still be starting or waiting for the person. The app's queue keeps checking it, so messages can be queued for it meanwhile. A timeout does not authorize another launch. |
| 原会话就绪 | Original session ready | The current launch supplied evidence that the specified session loaded. The member, pane and process still match. |
| Codex 数据目录 | Codex home | The data directory used by the launched Codex process. An identically named transcript in the sender's directory cannot confirm a delivery here. |
| 允许写入 | Safe to deliver | Delivery also requires the right recipient, a valid message, a clear input box and no conflicting approval or edit. |
| 未入队 | Not queued | The attempt ended before queuing. For a fixed message ID, no existing receipt was found. If the lookup failed, the result stays unknown. |
| 已排队 | Queued | The receipt is `Queued`. The message is waiting, possibly behind a draft or another input. |
| 送达未确认 | Delivery unconfirmed | `Delivering`, `Written` and `Unknown` retain their individual meanings. Check the original conversation and receipt before taking action. Never automatically resend. |
| 已收到 | Received | A matching receipt confirms the input reached the original conversation. The recipient may still be working. |
| 已取消 | Cancelled | The queue will not submit this item. Check the receipt for the reason. |

For example, a CLI caller can check `shifu inbox <member> <message-id>`. A `Written` receipt means the queue sent the input to the terminal and still needs evidence from the original conversation. Check that receipt again before taking action. Reusing an ID checks the existing item. Two distinct IDs can legitimately carry identical text. If a previous attempt might have written to the terminal, a second submission can duplicate it.

## What changes on wake

- Use the effective agent search path on the tmux **client**, including the saved shell directories and ordinary install locations. This matters when the caller is a background process. An existing dead pane is respawned without forcing out a replacement process.
- A small private attempt record under `agents/` starts before launch. A matching native resume hook must identify this attempt, pane, session and running process. Any hook of a turn in this session counts as well, in case the resume hook was lost. On macOS, a Codex build that omits that hook can instead show a loaded, empty composer while the pane process holds the writer file for this ID in this Codex home. That process holds the file itself only when Codex is started with Shifu's own `-c hooks…` flags; without them a background daemon of Codex does, and only a hook can confirm. A prompt during loading, an old transcript or a pane alone is insufficient. The check does not submit a probe, and gives the same answer to a caller without a UTF-8 locale, such as a scheduled job.
- A caller that needs the proof (`shifu tell`, `shifu ask`, a late answer, Resume Original Conversation) waits up to 30 seconds for it. Several callers wait for one start together, not one after the other. Opening the conversation with a click, `shifu resume` or Restart delivers nothing: it waits up to 10 seconds and reports only a start that failed. Only the member launch lock remains held during the wait. If the program exits, the sleep log records `wake-failed`. The saved ID and prior sleep state remain available for a retry.
- A program that still runs after that wait stays guarded and shows as Starting. `tell` and `ask` then queue their message and say that it waits for the start. The app's queue repeats the same check, on the same process, on its ordinary pass over the conversations. It checks on every pass at first and less often the longer the wake lasts, at least every 10 seconds. It finishes the wake when the proof is there, or puts the conversation back to sleep when the program has ended. A matching hook or another explicit request can finish it too. Nothing is checked for a conversation without an unfinished wake. When the caller was killed before it wrote the pane down, the next check or launch finds the running program by the attempt ID in its start command, so it is neither lost nor started twice.
- When the person goes on to another conversation in that program (`/new`, `/clear`), the first hook that names it ends the wake and the record follows them. Messages queued for the conversation they left are cancelled, never typed into the new one. A program that names another conversation on its own while it starts neither confirms the wake nor moves the record.
- Codex may say that the person went on only with their first prompt there. So right before the queue types into a woken Codex, it looks at the writer files the process holds. When it holds another conversation's and not this one's, the message stays queued. The same holds when it has no writer file open, provided it held this one's when the wake was proven and nothing has happened in the conversation since. This works on macOS only, and only for the conversation that was woken. Anywhere else a `/new` that has not been reported yet cannot be seen.
- Only untouched queued inputs for the same saved session and member can follow a verified change of pane. A guarded reply still belongs to its original wait. Drafts, cancellation, expiry and interrupted deliveries keep their existing protections.
- Successful verification renames the attempt record to a private receipt for this member and process. The queue uses that receipt when a waiting message reaches the front. Opening a tab no longer requires reading old inbox items. The next launch replaces the receipt, and removing the member removes it. There is no running history of attempts.
- Codex receipt checks follow the verified launch's provider directory. A background sender can have a different copy of the same session. That copy cannot confirm this message. If the launch directory cannot be verified, wait for a matching native hook.
- The exact-member operation is a backend entry point. A caller must supply the task ID, member name, kind, working directory and session ID. The regular Retry action for an untouched conversation keeps its usual behavior. The idle interval, exclusions, transcript retention and application permissions are unchanged.

## Local verification

Run the private tmux and queue fixtures from the repository root with `scripts/dev/isolated-test.sh cargo test --locked --test memory --test resume_status --test inbox_delivery --test wake_late`. They cover a missing program, an immediate exit, a successful retry, a duplicate click concurrent with a message, stale callbacks, interrupted writes and unsent drafts. `wake_late` covers starts that outlast their caller, and a random walk checks the rule above after every step (`SHIFU_TEST_WALK=<first>-<last>` gives it other seeds). The fake program exercises the native hook contract. Validate every native provider and version separately before offering a new entry point for it.
