#!/usr/bin/env python3
"""Count what the conversations in Shifu are waiting on, for docs/design/decision-queue.md.

Reads only the output of `shifu status --json` and `shifu status` (or saved copies of them given with
--status-json / --status-text). It prints counts, never the text of a conversation, so its output can be
pasted into a public document. It writes nothing and starts nothing.

    python3 scripts/design/decision_queue_census.py            # uses `shifu` on PATH, or $SHIFU_BIN
    python3 scripts/design/decision_queue_census.py --json     # the same counts as JSON
"""
from __future__ import annotations

import argparse
import json
import os
import re
import statistics
import subprocess
import sys
import time
from collections import Counter

WAITING = ("needs_approval", "needs_reply")
DAY = 86400

# The app's own rule (src/agent.rs asks_question): a needs_reply wait whose waiting_for ends on a question mark,
# once trailing markdown and closing brackets are dropped, is a question; otherwise it is a finished turn.
_TRAIL = re.compile(r"[\s*_`~)）]+$")

# A heuristic, not a parser: a question that can be answered "yes" or "no". Counts from it are estimates.
_YES_NO = re.compile(
    r"(吗[？?]|可以吗|好吗|行吗|要不要|是否|需不需要|能不能|可不可以"
    r"|\b(shall|should|can|may) i\b|\bdo you want\b|\bwant me to\b|\bok(ay)?\s*[?？]|\bgo ahead\b|\bproceed\b"
    r"|\bconfirm\b|\bmerge\b.*[?？]$)",
    re.IGNORECASE,
)
# A question that asks for a name, a value or an explanation is open, whatever else it contains.
_OPEN = re.compile(r"(\b(what|which|where|who|whom|how|when|why)\b|什么|哪|怎么|为什么|多少|几)", re.IGNORECASE)
# A question that names alternatives ("A or B", "还是", numbered choices). Also an estimate.
_CHOICE = re.compile(r"(还是|或者|\bor\b|(^|\s)[1-9][.)、]|\b[A-C][.)]\s)", re.IGNORECASE)


# A sign-off row of `shifu status` (src/sign.rs): "<task> (<task id>) · <state> · <what was checked>", under the
# heading "Task sign-offs" / "任务签字". Titles and summaries are free text and may hold "(x) · y · " themselves, so a
# row is the first task id followed by one of the states sign.rs writes, and only rows under that heading count.
_STATES = ("awaiting master sign-off", "等待师傅签字", "signed off", "已签字", "changes requested", "需要修改")
_SIGNOFF_ROW = re.compile(r" \([^()\s]+\) · (?P<state>" + "|".join(map(re.escape, _STATES)) + r") · ")
_SIGNOFF_HEADING = ("Task sign-offs", "任务签字")
AWAITING_MASTER = ("awaiting master sign-off", "等待师傅签字")
# src/bridge.rs status_sections: the terminal workbench's conversations and sign-offs follow this header. The census
# counts the app's conversations (`shifu status --json`), so sign-offs are split at it and reported apart.
_TERMINAL_HEADER = (
    "In the terminal workbench (started with shifu new; run shifu to open it):",
    "终端工作台里的对话（shifu new 开的；运行 shifu 打开它）：",
)


# src/sign.rs and src/bridge.rs: a history that could not be read, or a terminal workbench that could not be listed.
# Matched at the start of a line only, so a title or summary holding the same words does not count.
_UNREADABLE = ("Sign-offs unavailable", "签字不可读", "任务 ", "The terminal workbench's conversations could not be listed",
               "终端工作台的对话这次没列出来")


def signoffs(text: str) -> dict:
    """Pending master sign-offs in one section of the text. A row with more than one id-and-state match (a title or
    summary that looks like a row) is reported as ambiguous instead of guessed; an unreadable history makes the count
    a lower bound."""
    count, ambiguous, inside = 0, 0, False
    for line in text.splitlines():
        if line.strip() in _SIGNOFF_HEADING:
            inside = True
        elif not line.strip():
            inside = False
        elif inside:
            states = [m["state"] for m in _SIGNOFF_ROW.finditer(line)]
            if len(states) > 1:
                ambiguous += 1
            elif states and states[0] in AWAITING_MASTER:
                count += 1
    unreadable = any(
        line.strip().startswith(u) and (u != "任务 " or "的签字不可读：" in line) for line in text.splitlines() for u in _UNREADABLE
    )
    return {"awaiting": count, "ambiguous_rows": ambiguous, "complete": not unreadable}


def awaiting_master(text: str) -> int:
    return signoffs(text)["awaiting"]


def split_sections(text: str) -> tuple[str, str]:
    lines = text.splitlines(keepends=True)
    for i, line in enumerate(lines):
        if line.rstrip("\n") in _TERMINAL_HEADER:
            return "".join(lines[:i]), "".join(lines[i:])
    return text, ""


def is_question(text: str | None) -> bool:
    return bool(text) and _TRAIL.sub("", text).endswith(("?", "？"))


def shape(text: str) -> str:
    if _OPEN.search(text):
        return "open"
    if _CHOICE.search(text):
        return "names_alternatives"
    if _YES_NO.search(text):
        return "yes_no"
    return "open"


def age_bucket(days: float) -> str:
    if days < 1:
        return "under_1d"
    if days < 3:
        return "1d_to_3d"
    if days < 7:
        return "3d_to_7d"
    return "7d_or_more"


def census(rows: list[dict], text: str, now: float, terminal_queried: bool = True) -> dict:
    waiting = [r for r in rows if r.get("status") in WAITING]
    ages = sorted((now - r["since"]) / DAY for r in waiting if r.get("since"))
    kinds: Counter = Counter()
    shapes: Counter = Counter()
    for r in waiting:
        if r["status"] == "needs_approval":
            kind = "approval"
        elif not r.get("waiting_for"):
            kind = "reply_without_detail"
        elif is_question(r["waiting_for"]):
            kind = "reply_question"
            shapes[shape(r["waiting_for"])] += 1
        else:
            kind = "reply_finished_turn"
        kinds[kind] += 1
    app_text, terminal_text = split_sections(text)
    terminal = signoffs(terminal_text)
    if not terminal_queried:
        # src/bridge.rs terminal_part: with SHIFU_HOME set, the terminal workbench is not read at all.
        terminal = {"awaiting": None, "ambiguous_rows": None, "complete": None}
    return {
        "conversations": len(rows),
        "waiting": len(waiting),
        "waiting_by_agent": dict(Counter(r.get("kind", "?") for r in waiting)),
        "waiting_by_status": dict(Counter(r["status"] for r in waiting)),
        "waiting_by_kind": dict(kinds),
        "question_shape_estimate": dict(shapes),
        "waiting_age_days": {
            "buckets": dict(Counter(age_bucket(a) for a in ages)),
            "median": round(statistics.median(ages), 1) if ages else None,
            "oldest": round(ages[-1], 1) if ages else None,
            "over_1d": sum(a >= 1 for a in ages),
        },
        "asleep": sum(1 for r in rows if r.get("asleep")),
        "tasks_awaiting_master_signoff": awaiting_master(app_text),
        "signoff_read": {"app": signoffs(app_text), "terminal_workbench": terminal},
        "terminal_workbench_tasks_awaiting_master_signoff": terminal["awaiting"],
    }


def run_shifu(args: list[str]) -> str:
    binary = os.environ.get("SHIFU_BIN", "shifu")
    return subprocess.run([binary, *args], check=True, capture_output=True, text=True).stdout


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--status-json", help="a saved `shifu status --json` instead of running it")
    p.add_argument("--status-text", help="a saved `shifu status` instead of running it")
    p.add_argument("--now", type=float, help="epoch seconds to measure ages from (default: now)")
    p.add_argument("--json", action="store_true", help="print the counts as JSON")
    a = p.parse_args(argv)
    raw = open(a.status_json, encoding="utf-8").read() if a.status_json else run_shifu(["status", "--json"])
    text = open(a.status_text, encoding="utf-8").read() if a.status_text else run_shifu(["status"])
    # A live read with SHIFU_HOME set does not query the terminal workbench; a saved text says what it says.
    queried = bool(a.status_text) or not os.environ.get("SHIFU_HOME")
    result = census(json.loads(raw), text, a.now if a.now is not None else time.time(), queried)
    if a.json:
        print(json.dumps(result, indent=2, sort_keys=True))
    else:
        for key, value in result.items():
            print(f"{key}: {value}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
