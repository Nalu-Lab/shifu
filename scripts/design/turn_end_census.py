#!/usr/bin/env python3
"""Counts for docs/design/learn-from-pi-tutti-orca.md: who the waiting conversations are, and how Claude turns ended.

Reads `shifu status --json`, `tasks.json` in the Shifu home, and Claude Code's own transcripts. It prints counts
only, never a name, a path or any text of a conversation, so its output can go in a public document. It writes
nothing and starts nothing but `shifu status`.

    python3 -I scripts/design/turn_end_census.py --days 14     # `shifu` on PATH, or $SHIFU_BIN
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

INTERRUPTED = "[Request interrupted by user"


def roles(file: dict, live: set[str]) -> dict[str, str]:
    """Each conversation's part in its task, by the app's rule (`lead_of`, app/src-tauri/src/taskgoals.rs): with two
    or more members on record, the lead is the first in the stored order, else the first member."""
    out: dict[str, str] = {}
    for task in file.get("tasks") or []:
        members = [name for name in task.get("agents") or [] if name in live]
        if len(members) < 2:
            out.update({name: "alone in its task" for name in members})
            continue
        order = (file.get("agent_order") or {}).get(task.get("id")) or []
        lead = next(name for name in [*order, *members] if name in members)
        out.update({name: "lead" if name == lead else "not the lead" for name in members})
    return out


def reports_on(rows: list[dict], file: dict) -> int:
    """Finished turns waiting on the person whose conversation is not the lead, in tasks with reports back on (the
    field is stored only when they are off)."""
    part = roles(file, {row["name"] for row in rows})
    loud = {name for task in file.get("tasks") or [] if not task.get("quiet_reports") for name in task.get("agents") or []}
    return sum(row.get("wait_kind") == "turn_done" and part.get(row["name"]) == "not the lead" and row["name"] in loud
               for row in rows)


def waits(rows: list[dict], file: dict) -> Counter:
    part = roles(file, {row["name"] for row in rows})
    return Counter((part.get(row["name"], "in no task"), row["wait_kind"])
                   for row in rows if row.get("wait_kind") not in (None, "none"))


def _text(message: dict) -> str:
    content = message.get("content")
    if isinstance(content, str):
        return content
    return "".join(part.get("text", "") for part in content or [] if isinstance(part, dict))


def turn_ends(path: str, since: str) -> dict[str, str]:
    """Record id -> what ended the turn, for the main conversation only. A resumed session copies earlier records,
    so the caller counts each id once."""
    found: dict[str, str] = {}
    with open(path, "rb") as lines:
        for line in lines:
            if b"isApiErrorMessage" not in line and INTERRUPTED.encode() not in line:
                continue
            try:
                record = json.loads(line)
            except ValueError:
                continue
            if record.get("isSidechain") or record.get("timestamp", "") < since:
                continue
            if record.get("isApiErrorMessage") is True:
                found[record["uuid"]] = f"API error: {record.get('error') or 'not named'}"
            elif record.get("type") == "user" and _text(record.get("message") or {}).startswith(INTERRUPTED):
                found[record["uuid"]] = "interrupted by the person"
    return found


def main() -> None:
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--days", type=int, default=14)
    options.add_argument("--shifu-home", type=Path, default=Path.home() / ".shifu/app")
    options.add_argument("--claude-projects", type=Path, default=Path.home() / ".claude/projects")
    args = options.parse_args()

    print(time.strftime("%Y-%m-%d %H:%M:%S"))
    out = subprocess.run([os.environ.get("SHIFU_BIN", "shifu"), "status", "--json"], check=True, capture_output=True)
    rows, file = json.loads(out.stdout), json.loads((args.shifu_home / "tasks.json").read_text())
    counted = waits(rows, file)
    print(f"waiting: {sum(counted.values())}")
    for (part, kind), n in sorted(counted.items()):
        print(f"  {part}, {kind}: {n}")
    print(f"  of the finished turns not of a lead, in tasks with reports back on: {reports_on(rows, file)}")

    start = time.time() - args.days * 86400
    since = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(start))
    files = [str(p) for p in args.claude_projects.glob("*/*.jsonl") if p.stat().st_mtime >= start]
    ends: dict[str, str] = {}
    with ProcessPoolExecutor(4) as pool:
        for found in pool.map(turn_ends, files, [since] * len(files), chunksize=8):
            ends.update(found)
    print(f"Claude main-conversation records, last {args.days} days, {len(files)} transcripts:")
    for what, n in sorted(Counter(ends.values()).items()):
        print(f"  {what}: {n}")


if __name__ == "__main__":
    main()
