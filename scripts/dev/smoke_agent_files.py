#!/usr/bin/env python3
"""What the agents of one run of scripts/dev/smoke-real-agents.sh wrote under the person's ~/.claude, ~/.claude.json
and ~/.codex, and removing again what that run alone created.

Usage: smoke_agent_files.py <home> <stamp file> <token> <log folder> <shifu home>

- <stamp file> was created when the run began; <token> is the name of the run's own temporary folder, which every
  project folder of the run is inside (so every file an agent writes about one of them mentions it).
- The conversations' session ids are read from <shifu home>/agents/*.json (Shifu's records of the run).

Listed in <log folder>/home-files-touched.txt: every file under <home>/.claude and <home>/.codex changed since the run
began that mentions the token or one of the run's session ids, and <home>/.claude.json if it does. Files that may hold
credentials (auth.json, *credential*, .env*) are never opened. Transcripts of other projects in ~/.claude/projects (the
caller's own conversation among them, which may well quote the token) are not looked at.

Removed, and listed in <log folder>/home-files-removed.txt: of those, only what was created during the run in the
folders where an agent keeps the files of one conversation (`OWN`). A shared file (a history or index that other
conversations append to, a backup, ~/.claude.json) is never edited: rewriting it while others write could lose their
lines. Where the file system does not say when a file was created, nothing is removed.
"""
import json
import os
import re
import shutil
import sys
from pathlib import Path

# Folders where an agent keeps files of one conversation only (a project's transcripts, a session's shell snapshot,
# state or lock file).
OWN = (
    ".claude/projects", ".claude/shell-snapshots", ".claude/session-env", ".claude/file-history", ".claude/todos",
    ".claude/debug", ".codex/sessions", ".codex/shell_snapshots", ".codex/thread-writer-locks",
    ".codex/tui-thread-reference-capabilities",
)
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")


def secret(name):
    return name in ("auth.json", ".credentials.json") or "credential" in name.lower() or name.startswith(".env")


def session_ids(shifu_home):
    ids = set()
    for record in sorted(Path(shifu_home, "agents").glob("*.json")):
        try:
            session = json.loads(record.read_text()).get("session_id")
        except (OSError, ValueError):
            continue
        if isinstance(session, str) and session:
            ids.add(session)
    return ids


def birth(path):
    """When the file was created, or None where the file system does not say."""
    return getattr(os.lstat(path), "st_birthtime", None)


def survey(home, stamp, token, shifu_home):
    """(touched, removable): the files the run's agents changed, and the ones the run alone created."""
    started = os.stat(stamp)
    since = started.st_mtime - 1
    born_since = getattr(started, "st_birthtime", None)
    born_since = None if born_since is None else born_since - 1
    marks = {token} | session_ids(shifu_home)
    projects = os.path.join(home, ".claude/projects")
    own = [os.path.join(home, p) for p in OWN]

    def mentions(path):
        if any(m in path for m in marks):
            return True
        try:
            with open(path, "rb") as f:
                data = f.read()
        except OSError:
            return False
        return any(m.encode() in data for m in marks)

    touched = []
    for root in (os.path.join(home, ".claude"), os.path.join(home, ".codex")):
        for dirpath, dirnames, filenames in os.walk(root):
            if os.path.dirname(dirpath) == projects and token not in os.path.basename(dirpath):
                dirnames[:] = []
                continue
            for name in filenames:
                path = os.path.join(dirpath, name)
                try:
                    st = os.lstat(path)
                except OSError:
                    continue
                if secret(name) or st.st_mtime < since or not mentions(path):
                    continue
                touched.append(path)
    config = os.path.join(home, ".claude.json")
    if os.path.isfile(config) and os.stat(config).st_mtime >= since and mentions(config):
        touched.append(config)
    # A conversation's id also names files that hold nothing of the run (Codex's empty per-thread lock files): the ids
    # are Shifu's records, plus those in the names of this run's files (a Codex never prompted has no id in Shifu).
    ids = (marks - {token}) | {m for p in touched for m in UUID.findall(os.path.basename(p))}
    for top in own:
        if not os.path.isdir(top):
            continue
        for name in os.listdir(top):
            path = os.path.join(top, name)
            if path not in touched and any(i in name for i in ids) and os.lstat(path).st_mtime >= since:
                touched.append(path)

    removable = []
    if born_since is None:
        return sorted(set(touched)), removable
    for path in touched:
        top = next((d for d in own if path.startswith(d + os.sep)), None)
        if top is None or not os.path.lexists(path) or birth(path) < born_since:
            continue
        # A folder of its own (a project's transcripts, a session's state) goes whole when it was born in the run and
        # is named after the run's folder or one of its conversations.
        first = os.path.join(top, os.path.relpath(path, top).split(os.sep)[0])
        if first != path and os.path.isdir(first) and not os.path.islink(first) and birth(first) >= born_since \
                and (token in os.path.basename(first) or any(i in os.path.basename(first) for i in ids)):
            path = first
        elif first != path and os.path.isdir(first) and top == projects:
            # Another project's folder is never touched (it is not walked either).
            continue
        if path not in removable:
            removable.append(path)
    return sorted(set(touched)), removable


def remove(paths):
    done = []
    for path in paths:
        if os.path.isdir(path) and not os.path.islink(path):
            shutil.rmtree(path, ignore_errors=True)
        elif os.path.lexists(path):
            os.remove(path)
        done.append(path)
    return sorted(done)


def main(argv):
    if len(argv) != 6:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    home, stamp, token, log, shifu_home = argv[1:]
    touched, removable = survey(home, stamp, token, shifu_home)
    removed = remove(removable)
    Path(log, "home-files-touched.txt").write_text("".join(p + "\n" for p in touched))
    Path(log, "home-files-removed.txt").write_text("".join(p + "\n" for p in removed))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
