#!/usr/bin/env python3
"""Count Claude Code turns that ended without a normal Stop, for docs/design/learn-from-pi-tutti-orca.md.

Reads Claude Code's own transcripts and prints counts only, never a path or any text of a conversation, so its output
can go in a public document. It writes nothing and starts nothing. Who waits on the person is counted by
decision_queue_census.py.

    python3 -I scripts/design/turn_end_census.py --days 14
"""
from __future__ import annotations

import argparse
import json
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

# The whole message Claude Code records when the person stops a turn; a message that only quotes it is not one.
INTERRUPTED = ("[Request interrupted by user]", "[Request interrupted by user for tool use]")
# The error types of the StopFailure hook (code.claude.com/docs/en/hooks). Anything else is shown as "other".
ERRORS = ("rate_limit", "authentication_failed", "oauth_org_not_allowed", "account_on_hold", "billing_error",
          "invalid_request", "model_not_found", "server_error", "max_output_tokens", "cloud_credential_error",
          "unknown")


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
            if b"isApiErrorMessage" not in line and b"[Request interrupted by user" not in line:
                continue
            try:
                record = json.loads(line)
            except ValueError:
                continue
            if record.get("isSidechain") or record.get("timestamp", "") < since:
                continue
            if record.get("isApiErrorMessage") is True:
                error = record.get("error")
                found[record["uuid"]] = f"API error: {error if error in ERRORS else 'other'}"
            elif record.get("type") == "user" and _text(record.get("message") or {}).strip() in INTERRUPTED:
                found[record["uuid"]] = "interrupted by the person"
    return found


def main() -> None:
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--days", type=int, default=14)
    options.add_argument("--claude-projects", type=Path, default=Path.home() / ".claude/projects")
    args = options.parse_args()

    start = time.time() - args.days * 86400
    since = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(start))
    files = [str(p) for p in args.claude_projects.glob("*/*.jsonl") if p.stat().st_mtime >= start]
    ends: dict[str, str] = {}
    with ProcessPoolExecutor(4) as pool:
        for found in pool.map(turn_ends, files, [since] * len(files), chunksize=8):
            ends.update(found)
    print(time.strftime("%Y-%m-%d %H:%M:%S"), f"last {args.days} days, {len(files)} transcripts")
    for what, n in sorted(Counter(ends.values()).items()):
        print(f"  {what}: {n}")


if __name__ == "__main__":
    main()
