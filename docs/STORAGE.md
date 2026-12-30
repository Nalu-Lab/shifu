# Inspect This Mac

Open **Process Monitor → Inspect This Mac** (**进程监控 → 查看本机占用**) for an explicit local storage reading.
Closing the dialog cancels the native worker. Repeated opens share the current dialog and scan; late replies cannot
replace its contents or saved summary. There is no timer or persistent file index, and inspection starts no agents.

The selected roots are Codex's `sessions`, `archived_sessions` and `attachments` under `CODEX_HOME` (otherwise
`~/.codex`), Shifu's `drops`, and the computer helper's `screenshots` directory under `SHIFU_COMPUTER_HOME`
(otherwise `~/.shifu/computer`). Each root and the measurement time appear with the result. Deliverables elsewhere,
developer builds, other providers, other Macs and external copies are outside this reading.

**Allocated disk space / 磁盘占用** counts allocated file blocks (`st_blocks × 512`); **File bytes / 文件字节数**
counts file lengths, including the compressed size of compressed files. **Logical bytes / 逻辑字节数** would require
decompression and is not measured by this metadata-only inspection. MB, GB and kB are decimal. Every `(device, inode)` is counted once across the selected roots.
Independent copies remain separate allocations. APFS shared or exclusive blocks and byte-identical content are not
verified, so these totals do not estimate reclaimable space and offer no deletion action.

Codex session IDs come from Shifu's existing in-memory conversation list. Inspection resolves them through
`state_5.sqlite`, selecting only `threads(id, rollout_path)` and
`thread_spawn_edges(parent_thread_id, child_thread_id)`. Child edges and session IDs are deduplicated, including cycles.
The linked allocation is a **subset of the session directories**, never an extra total. Shared databases, WAL and SHM
are listed separately. Unindexed files have unknown ownership. No transcript file, compressed transcript, first
message, title, preview or message body is read.

**Indexed path / 索引路径** is the filename recorded by Codex. **Stored file / 实存文件** is the file found
by the current scan. Codex can still index `a.jsonl` after storing it as `a.jsonl.zst`. If the indexed file
is absent, inspection accepts only that same path with `.zst` appended, within the scanned session roots.
An explicit index entry for the same file, including a hard link, takes precedence over this fallback.
When multiple missing rows claim one compressed file, none gets its bytes by fallback. If both files exist,
the original path wins and a separate unindexed copy keeps the reading incomplete. Multiple hard links to one
unindexed file contribute one issue. No file is decompressed or renamed.

The reader runs the system `sqlite3` through macOS `sandbox-exec`, with READONLY, NOFOLLOW, `query_only`, disabled
trusted schema and a single compound metadata SELECT. This preserves WAL snapshot consistency while the OS denies
all file writes and network access, including attempts to recreate a sidecar after a writer exits. Missing tools,
unsafe sidecars, denied coordination, query errors, a five-second timeout or output beyond 16 MiB make attribution
incomplete; there is no unsandboxed fallback. Cancellation kills and reaps only that query's process group. No database
table, sidecar or session file is changed. System-tool startup reads are allowed; query fields and startup SQL are fixed.
Directory traversal uses held descriptors, rejects symlinks and nonregular files, and excludes cloud placeholders
before opening them for content. No cloud download is requested. Files and directories are rechecked for changes.

Unreadable, changing, outside-root, unindexed or unresolved data makes the result visibly incomplete. It cannot replace
the last complete summary or produce a change estimate. A single local aggregate summary retains the fixed root names,
totals, stable machine identity, timestamp and unit; it contains no file list or transcript content. Complete readings
are compared only on the same Mac with the same roots and units. Linked-subset differences additionally require the
same opaque session-set fingerprint. An unavailable machine identity disables comparisons.

## Verification

Native fixtures cover directory/subset accounting, duplicate edges, cycles, hard links, independent compressed copies,
unindexed files, excluded outside paths, missing metadata, cancellation, read-only database behavior and nonregular
entries. Frontend tests cover repeated requests, late responses, complete-only persistence, unit/scope changes and a
200-action seeded open/close/reply walk. The browser fixture uses production dialog rendering and fixture IPC only;
it opens no real conversations and can run in the offscreen WebKit runner.
