#!/usr/bin/env python3
"""What the agents of one run of scripts/dev/smoke-real-agents.sh wrote under the person's ~/.claude, ~/.claude.json
and ~/.codex, and removing again what belongs to that run's own conversations.

Usage: smoke_agent_files.py <home> <stamp file> <run folder> <log folder> <shifu home>

- <stamp file> was created when the run began. <run folder> is the run's own temporary folder (its name is unique);
  every project folder of the run is inside it, and <shifu home> is <run folder>/home.

Listed in <log folder>/home-files-touched.txt: every regular file under <home>/.claude and <home>/.codex changed since
the run began that mentions the run folder's name or one of the run's conversations, and <home>/.claude.json if it
does. Files that may hold credentials (auth.json, *credential*, .env*) are never opened, nor is anything but a regular
file (a FIFO would block), and no link is followed. Transcripts of other projects in ~/.claude/projects (the caller's
own conversation among them, which may well quote the run folder) are not looked at.

Removed, and listed in <log folder>/home-files-removed.txt: only files and folders created during the run that belong
to one of the run's own conversations, proven by Shifu's records or the agent's own, not by a mention:
- Claude's transcript folder of a project inside the run folder (~/.claude/projects/<the project's path, dashed>);
- files named after a conversation of the run, in the folders where an agent keeps one conversation's files (`OWN`).
  A conversation is the run's when Shifu recorded its session id in <shifu home>, when its Codex transcript says it
  ran in a folder inside the run folder (`session_meta`), or when its Codex shell snapshot exports this run's
  SHIFU_HOME (a Codex that was never prompted has no transcript and no id in Shifu yet).
A shared file (a history or index others append to, a backup, ~/.claude.json) is never edited: rewriting it while
others write could lose their lines. Where the file system does not say when a file was created, nothing is removed.
What could not be removed is listed in <log folder>/home-files-not-removed.txt, and the exit status is then 1.
"""
import json
import os
import re
import shutil
import stat
import sys
from pathlib import Path

# Folders where an agent keeps the files of one conversation, named after it.
OWN = (
    ".claude/shell-snapshots", ".claude/session-env", ".claude/file-history", ".claude/todos", ".claude/debug",
    ".codex/shell_snapshots", ".codex/thread-writer-locks", ".codex/tui-thread-reference-capabilities",
)
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
ROLLOUT = re.compile(r"^rollout-.*-(" + UUID.pattern + r")\.jsonl$")


def secret(name):
    return name in ("auth.json", ".credentials.json") or "credential" in name.lower() or name.startswith(".env")


def regular(path):
    try:
        return stat.S_ISREG(os.lstat(path).st_mode)
    except OSError:
        return False


def read(path, limit=None):
    """The bytes of a regular file (never a credential file), or b''."""
    if secret(os.path.basename(path)) or not regular(path):
        return b""
    try:
        with open(path, "rb") as f:
            return f.read() if limit is None else f.read(limit)
    except OSError:
        return b""


def birth(path):
    """When the file was created, or None where the file system does not say."""
    return getattr(os.lstat(path), "st_birthtime", None)


def claude_slug(path):
    return re.sub(r"[^A-Za-z0-9]", "-", path)


def shifu_sessions(shifu_home):
    ids = set()
    for record in sorted(Path(shifu_home, "agents").glob("*.json")):
        try:
            session = json.loads(read(str(record)) or b"{}").get("session_id")
        except ValueError:
            continue
        if isinstance(session, str) and UUID.fullmatch(session):
            ids.add(session)
    return ids


def walk_files(root, skip_dir=lambda d: False):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if not skip_dir(os.path.join(dirpath, d))]
        for name in filenames:
            yield os.path.join(dirpath, name)


def run_conversations(home, run, shifu_home, since):
    """The session ids of the run's own conversations (see the module's description)."""
    ids = shifu_sessions(shifu_home)
    prefix = run.rstrip("/") + "/"
    sessions = os.path.join(home, ".codex/sessions")
    for path in walk_files(sessions) if os.path.isdir(sessions) else ():
        m = ROLLOUT.match(os.path.basename(path))
        if not m or not regular(path) or os.lstat(path).st_mtime < since:
            continue
        first = read(path, 1 << 20).split(b"\n", 1)[0]
        try:
            meta = json.loads(first)
        except ValueError:
            continue
        payload = meta.get("payload") if isinstance(meta, dict) and meta.get("type") == "session_meta" else None
        cwd = payload.get("cwd") if isinstance(payload, dict) else None
        if isinstance(cwd, str) and (cwd + "/").startswith(prefix) and payload.get("id") == m.group(1):
            ids.add(m.group(1))
    exported = re.compile(rb"^(?:export |declare -x )?SHIFU_HOME=['\"]?" + re.escape(os.path.join(run, "home").encode())
                          + rb"['\"]?$", re.M)
    snapshots = os.path.join(home, ".codex/shell_snapshots")
    for name in os.listdir(snapshots) if os.path.isdir(snapshots) else ():
        path = os.path.join(snapshots, name)
        m = UUID.match(name)
        if m and regular(path) and os.lstat(path).st_mtime >= since and exported.search(read(path)):
            ids.add(m.group(0))
    return ids


def survey(home, stamp, run, shifu_home):
    """(touched, removable): the files the run's agents changed, and those that belong to the run's conversations."""
    started = os.stat(stamp)
    since = started.st_mtime - 1
    born_since = getattr(started, "st_birthtime", None)
    born_since = None if born_since is None else born_since - 1
    token = os.path.basename(run.rstrip("/"))
    ids = run_conversations(home, run, shifu_home, since)
    marks = [token.encode()] + [i.encode() for i in ids]
    projects = os.path.join(home, ".claude/projects")
    mine = claude_slug(run.rstrip("/")) + "-"

    touched = []
    for root in (os.path.join(home, ".claude"), os.path.join(home, ".codex")):
        other_project = lambda d: os.path.dirname(d) == projects and not os.path.basename(d).startswith(mine)
        for path in walk_files(root, other_project):
            if secret(os.path.basename(path)) or not regular(path) or os.lstat(path).st_mtime < since:
                continue
            if any(m.decode() in path for m in marks) or any(m in read(path) for m in marks):
                touched.append(path)
    config = os.path.join(home, ".claude.json")
    if regular(config) and os.lstat(config).st_mtime >= since and any(m in read(config) for m in marks):
        touched.append(config)

    removable = []
    if born_since is None:
        return sorted(set(touched)), removable
    born = lambda p: birth(p) >= born_since
    if os.path.isdir(projects):
        for name in sorted(os.listdir(projects)):
            path = os.path.join(projects, name)
            if name.startswith(mine) and not os.path.islink(path) and os.path.isdir(path) and born(path):
                removable.append(path)
    for top in (os.path.join(home, d) for d in OWN):
        if not os.path.isdir(top):
            continue
        for name in sorted(os.listdir(top)):
            path = os.path.join(top, name)
            if any(i in name for i in ids) and born(path):
                removable.append(path)
    sessions = os.path.join(home, ".codex/sessions")
    for path in walk_files(sessions) if os.path.isdir(sessions) else ():
        m = ROLLOUT.match(os.path.basename(path))
        if m and m.group(1) in ids and regular(path) and born(path):
            removable.append(path)
    return sorted(set(touched)), sorted(set(removable))


def remove(paths):
    """(removed, failed)."""
    removed, failed = [], []
    for path in paths:
        try:
            if os.path.isdir(path) and not os.path.islink(path):
                shutil.rmtree(path)
            else:
                os.remove(path)
        except OSError as e:
            failed.append(f"{path} ({e.strerror or e})")
            continue
        (failed.append(f"{path} (still there)") if os.path.lexists(path) else removed.append(path))
    return removed, failed


def main(argv):
    if len(argv) != 6:
        print("usage: smoke_agent_files.py <home> <stamp file> <run folder> <log folder> <shifu home>", file=sys.stderr)
        return 2
    home, stamp, run, log, shifu_home = argv[1:]
    touched, removable = survey(home, stamp, run, shifu_home)
    removed, failed = remove(removable)
    Path(log, "home-files-touched.txt").write_text("".join(p + "\n" for p in touched))
    Path(log, "home-files-removed.txt").write_text("".join(p + "\n" for p in removed))
    Path(log, "home-files-not-removed.txt").write_text("".join(p + "\n" for p in failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
