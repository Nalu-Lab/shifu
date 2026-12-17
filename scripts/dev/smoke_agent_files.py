#!/usr/bin/env python3
"""What the agents of one run of scripts/dev/smoke-real-agents.sh wrote under the person's ~/.claude, ~/.claude.json
and ~/.codex, and removing again what belongs to that run's own conversations.

Usage: smoke_agent_files.py <home> <stamp file> <run folder> <log folder>

- <stamp file> was created when the run began. <run folder> is the run's own temporary folder (its name is unique);
  every project folder of the run is inside it, and its Shifu home is <run folder>/home (taken from there, never
  given separately, and not used if any part of it is a link).

Listed in <log folder>/home-files-touched.txt (and in the run's summary): the files under <home>/.claude and
<home>/.codex, and <home>/.claude.json, changed since the run began that belong to the run's conversations or are shared
files the run wrote into (`SHARED`); a file is the run's by a conversation id, not by the folder it is in. Any other file that mentions the run folder (another conversation quoting it) goes
to <log folder>/home-files-mentioning-run.txt only, so that a published summary names no one else's conversation. Files
that may hold credentials (auth.json, *credential*, .env*) are never opened, nor is anything but a regular file (a FIFO
would block), and no link is followed. Transcripts of other projects in ~/.claude/projects are not looked at.

Removed, and listed in <log folder>/home-files-removed.txt: only files and folders created during the run that belong
to one of the run's own conversations, proven by Shifu's records or the agent's own, never by a mention:
- in Claude's transcript folder of each project folder of the run (~/.claude/projects/<its path, dashed>, by that exact
  name), the run's conversations' transcripts, then the empty memory folder Claude makes and the folder itself, each
  only if nothing else is left in it;
- a Codex transcript (rollout-<time>-<id>.jsonl) or a file of the exact name an agent gives one conversation's file
  in its own folders (`OWN`), for a conversation of the run. A conversation is the run's when Shifu recorded its
  session id in the run's Shifu home, or, for a Codex never prompted (no id in Shifu yet), when its shell snapshot exports this
  run's SHIFU_HOME and no transcript of that thread says it ran outside the run folder. Having run in a folder inside
  the run folder is not enough by itself, and a Codex transcript that does not say it ran inside the run folder
  outweighs any other evidence.
Nothing is removed through a link, nor when ~/.claude or ~/.codex is a link, nor where the file system does not say
when a file was created. A shared file (a history or index others append to, a backup, ~/.claude.json) is never
edited: rewriting it while others write could lose their lines. What could not be removed is listed in
<log folder>/home-files-not-removed.txt, and the exit status is then 1.
"""
import json
import os
import re
import shutil
import stat
import sys
from pathlib import Path

# Where an agent keeps the files of one conversation, and the exact name of each: `{id}` is the conversation's id.
# Kind "dir" is a real folder, "file" a regular file; a link is never one of them.
OWN = (
    (".claude/session-env", r"{id}", "dir"),
    (".claude/file-history", r"{id}", "dir"),
    (".claude/todos", r"{id}-agent-{id}\.json", "file"),
    (".claude/debug", r"{id}\.txt", "file"),
    (".codex/shell_snapshots", r"{id}\.[0-9]+\.sh", "file"),
    (".codex/thread-writer-locks", r"{id}\.lock", "file"),
    (".codex/tui-thread-reference-capabilities", r"{id}", "file"),
)
# Files every conversation writes into: the run's part of them stays, and is named in the summary.
SHARED = (".claude.json", ".claude/history.jsonl", ".codex/session_index.jsonl", ".claude/backups/")
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
ROLLOUT = re.compile(r"^rollout-.*-(" + UUID.pattern + r")\.jsonl$")


def secret(name):
    return name in ("auth.json", ".credentials.json") or "credential" in name.lower() or name.startswith(".env")


def regular(path):
    try:
        return stat.S_ISREG(os.lstat(path).st_mode)
    except OSError:
        return False


def fresh(path, since):
    """A regular file changed since `since`, from one stat (another agent may remove it at any moment)."""
    try:
        st = os.lstat(path)
    except OSError:
        return False
    return stat.S_ISREG(st.st_mode) and st.st_mtime >= since


def real_dir(path):
    """A folder that is not a link, under parents that are not links either (up to the agent's own folder)."""
    try:
        return stat.S_ISDIR(os.lstat(path).st_mode)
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


def contains_any(path, marks):
    """Whether a regular file (never a credential file) holds one of `marks`, read once in bounded chunks."""
    if not marks or secret(os.path.basename(path)) or not regular(path):
        return False
    keep = max(len(m) for m in marks) - 1
    tail = b""
    try:
        with open(path, "rb") as f:
            while True:
                chunk = f.read(1 << 20)
                if not chunk:
                    return False
                window = tail + chunk
                if any(m in window for m in marks):
                    return True
                tail = window[-keep:] if keep else b""
    except OSError:
        return False


def birth(path):
    """When the file was created, or None where the file system does not say."""
    try:
        return getattr(os.lstat(path), "st_birthtime", None)
    except OSError:
        return None


def claude_slug(path):
    return re.sub(r"[^A-Za-z0-9]", "-", path)


def shifu_sessions(run):
    """The session ids in Shifu's records of the run: <run folder>/home/agents, and only if no part of that is a link
    (records linked in from another Shifu home would name other people's conversations)."""
    agents = os.path.join(run, "home", "agents")
    if not all(real_dir(p) for p in (run, os.path.join(run, "home"), agents)):
        return set()
    ids = set()
    for name in sorted(os.listdir(agents)):
        record = os.path.join(agents, name)
        if not name.endswith(".json") or not regular(record):
            continue
        try:
            session = json.loads(read(record) or b"{}").get("session_id")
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


def first_line(path, limit=1 << 20):
    try:
        with open(path, "rb") as f:
            return f.readline(limit)
    except OSError:
        return b""


def run_conversations(home, run, since):
    """(ids, transcripts): the session ids of the run's own conversations (see the module's description), and the Codex
    transcripts that were checked for them, as (path, device, inode), the only ones that may be removed."""
    prefix = run.rstrip("/") + "/"
    inside = lambda cwd: isinstance(cwd, str) and (cwd + "/").startswith(prefix)
    candidates = shifu_sessions(run)
    # A Codex never prompted has no id in Shifu's records yet: its shell snapshot exporting this run's SHIFU_HOME (only
    # the run's tmux server gives its panes that) makes it a candidate too.
    exported = re.compile(rb"^(?:export |declare -x )?SHIFU_HOME=['\"]?" + re.escape(os.path.join(run, "home").encode())
                          + rb"['\"]?$", re.M)
    snapshots = os.path.join(home, ".codex/shell_snapshots")
    for name in os.listdir(snapshots) if real_dir(snapshots) else ():
        path = os.path.join(snapshots, name)
        m = re.fullmatch(r"(" + UUID.pattern + r")\.[0-9]+\.sh", name)
        if m and fresh(path, since) and exported.search(read(path)):
            candidates.add(m.group(1))
    # Every Codex transcript of a candidate, old ones included: the transcript is the agent's own word on where it ran.
    # A folder inside the run folder proves nothing by itself (anyone can start a Codex there); one transcript that
    # does not say it ran inside the run folder rules the thread out, whatever else says otherwise.
    found, doubtful = [], set()
    sessions = os.path.join(home, ".codex/sessions")
    for path in walk_files(sessions) if real_dir(sessions) else ():
        m = ROLLOUT.match(os.path.basename(path))
        if not m or m.group(1) not in candidates:
            continue
        try:
            st = os.lstat(path)
            meta = json.loads(first_line(path)) if stat.S_ISREG(st.st_mode) else None
        except (OSError, ValueError):
            meta = None
        payload = meta.get("payload") if isinstance(meta, dict) and meta.get("type") == "session_meta" else None
        cwd = payload.get("cwd") if isinstance(payload, dict) and payload.get("id") == m.group(1) else None
        if inside(cwd):
            found.append((m.group(1), path, st.st_dev, st.st_ino))
        else:
            doubtful.add(m.group(1))
    ids = candidates - doubtful
    return ids, [(path, dev, ino) for thread, path, dev, ino in found if thread in ids]


def survey(home, stamp, run):
    """(run files, other mentions, removable): the files the run's agents changed, files of others that mention the run
    folder, and the files that belong to the run's conversations."""
    started = os.stat(stamp)
    since = started.st_mtime - 1
    born_since = getattr(started, "st_birthtime", None)
    born_since = None if born_since is None else born_since - 1
    token = os.path.basename(run.rstrip("/"))
    ids, transcripts = run_conversations(home, run, since) if real_dir(os.path.join(home, ".codex")) \
        else (shifu_sessions(run), [])
    marks = [token.encode()] + [i.encode() for i in ids]
    projects = os.path.join(home, ".claude/projects")
    mine = claude_slug(run.rstrip("/")) + "-"

    touched = []
    # A linked agent folder is not scanned at all (os.walk would follow it): nothing there is listed or removed.
    for root in (r for r in (os.path.join(home, ".claude"), os.path.join(home, ".codex")) if real_dir(r)):
        other_project = lambda d: os.path.dirname(d) == projects and not os.path.basename(d).startswith(mine)
        for path in walk_files(root, other_project):
            if secret(os.path.basename(path)) or not fresh(path, since):
                continue
            if any(m.decode() in path for m in marks) or contains_any(path, marks):
                touched.append(path)
    config = os.path.join(home, ".claude.json")
    if fresh(config, since) and contains_any(config, marks):
        touched.append(config)

    # Each agent's folder on its own: a missing or linked ~/.codex stops nothing in ~/.claude, and the other way round.
    usable = lambda rel: real_dir(os.path.join(home, rel.split("/")[0]))
    removable = []
    if born_since is not None:
        born = lambda p: (birth(p) or 0) >= born_since
        # Claude's transcript folder of each of the run's project folders, by its exact name (the dashed name loses
        # folder boundaries, so a prefix would also take "<run>-copy/..."). Only the run's conversations' transcripts
        # in it go; the folder itself only when nothing else is left in it (see `remove`).
        exact = {claude_slug(os.path.join(run, d)) for d in os.listdir(run) if real_dir(os.path.join(run, d))} \
            if real_dir(run) else set()
        if usable(".claude") and real_dir(projects):
            for name in sorted(exact & set(os.listdir(projects))):
                folder = os.path.join(projects, name)
                if not real_dir(folder) or not born(folder):
                    continue
                for entry in sorted(os.listdir(folder)):
                    path = os.path.join(folder, entry)
                    stem = entry[:-len(".jsonl")] if entry.endswith(".jsonl") else entry
                    if stem in ids and (regular(path) if entry.endswith(".jsonl") else real_dir(path)) and born(path):
                        removable.append(identity(path))
                    elif entry == "memory" and real_dir(path) and born(path):
                        removable.append(path + os.sep)  # Claude makes it empty at start; it goes only if still empty
                removable.append(folder + os.sep)
        for folder, form, kind in OWN:
            top = os.path.join(home, folder)
            if not usable(folder) or not real_dir(top):
                continue
            names = [re.compile(form.replace("{id}", re.escape(i))) for i in ids]
            for name in sorted(os.listdir(top)):
                path = os.path.join(top, name)
                if not any(n.fullmatch(name) for n in names):
                    continue
                if (real_dir(path) if kind == "dir" else regular(path)) and born(path):
                    removable.append(identity(path))
        # Only the transcripts checked above, and only if each is still the very file that was checked.
        for path, dev, ino in transcripts if usable(".codex") else ():
            try:
                st = os.lstat(path)
            except OSError:
                continue
            if stat.S_ISREG(st.st_mode) and (st.st_dev, st.st_ino) == (dev, ino) and born(path):
                removable.append(identity(path))
    # What the summary names: the run's own files and the shared files the run wrote into. Any other file that only
    # mentions the run folder (another conversation quoting it) stays in the local log, not in a published summary.
    # A file is the run's by the id of one of its conversations, not by the folder it is in.
    own_marks = list(ids)
    shared = [os.path.join(home, p) for p in SHARED]
    def attributable(path):
        return any(m in path for m in own_marks) or any(path == p or (p.endswith("/") and path.startswith(p)) for p in shared)
    run_files = sorted({p for p in touched if attributable(p)})
    mentions = sorted({p for p in touched if not attributable(p)})
    # Files first, then the project folders they leave empty.
    files = sorted({e for e in removable if e is not None and not isinstance(e, str)})
    folders = sorted({e for e in removable if isinstance(e, str)}, key=lambda p: (-p.count(os.sep), p))
    return run_files, mentions, files + folders


def identity(path):
    """What a file or folder was when it was checked: removed later only if it is still exactly that."""
    try:
        st = os.lstat(path)
    except OSError:
        return None  # gone since it was looked at: nothing to remove
    return path, st.st_dev, st.st_ino, stat.S_IFMT(st.st_mode)


def remove(entries):
    """(removed, failed). An entry is a folder path ending in a separator (removed only when empty), or the identity of
    a checked file or folder (removed only if the same file or folder is still there)."""
    removed, failed = [], []
    for entry in entries:
        if isinstance(entry, str):
            path = entry
            # A run project's transcript folder (or its memory folder): removed only once nothing but the run's own
            # files was in it.
            folder = path.rstrip(os.sep)
            try:
                os.rmdir(folder)
                removed.append(folder)
            except OSError as e:
                left = sorted(os.listdir(folder)) if real_dir(folder) else []
                if left:
                    print(f"kept {folder}: it holds more than the run's conversations ({', '.join(left[:5])})",
                          file=sys.stderr)
                elif os.path.lexists(folder):
                    failed.append(f"{folder} ({e.strerror or e})")
            continue
        path, dev, ino, kind = entry
        try:
            st = os.lstat(path)
        except OSError:
            continue  # gone already
        if (st.st_dev, st.st_ino, stat.S_IFMT(st.st_mode)) != (dev, ino, kind):
            failed.append(f"{path} (changed after it was checked; left alone)")
            continue
        try:
            if stat.S_ISDIR(kind):
                shutil.rmtree(path)
            else:
                os.remove(path)
        except OSError as e:
            failed.append(f"{path} ({e.strerror or e})")
            continue
        (failed.append(f"{path} (still there)") if os.path.lexists(path) else removed.append(path))
    return removed, failed


def main(argv):
    if len(argv) != 5:
        print("usage: smoke_agent_files.py <home> <stamp file> <run folder> <log folder>", file=sys.stderr)
        return 2
    home, stamp, run, log = argv[1:]
    touched, mentions, removable = survey(home, stamp, run)
    removed, failed = remove(removable)
    Path(log, "home-files-touched.txt").write_text("".join(p + "\n" for p in touched))
    Path(log, "home-files-mentioning-run.txt").write_text("".join(p + "\n" for p in mentions))
    Path(log, "home-files-removed.txt").write_text("".join(p + "\n" for p in removed))
    Path(log, "home-files-not-removed.txt").write_text("".join(p + "\n" for p in failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
