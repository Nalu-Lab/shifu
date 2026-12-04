#!/usr/bin/env python3
"""Points a package's Markdown links that would dangle inside the package at the repository on GitHub instead.

    python3 scripts/release/relink-docs.py <package dir> <git ref> [<path in package>=<path in repo> ...]

The guides link each other relatively, which works on GitHub; a package ships only some of them (and the remote
archive renames one), so "Back to Shifu", the language switch and links to guides left out would lead nowhere.
Every relative link in a .md file of the package whose target is not in the package becomes
https://github.com/Nalu-Lab/shifu/blob/<git ref>/<repo path>. A file sits at the same path in the package and in the
repo unless a <path in package>=<path in repo> pair says otherwise. Links that resolve inside the package, absolute
URLs and #anchors are left alone, and so is a link that climbs above the repository (reported on stderr); code spans
and fenced blocks are not read; .app bundles are not entered. Standard library only.
"""
import logging
import os
import posixpath
import re
import sys

REPO = "https://github.com/Nalu-Lab/shifu/blob"
LINK = re.compile(r"(\]\()([^)\s]+)(\))")
# A fence may sit in a list item or a quote; its info string cannot hold a backtick.
FENCE = re.compile(r"[ \t]*(?:>[ \t]*)*(`{3,}|~{3,})(.*)")
BLANK_LINE = re.compile(r"\n[ \t]*\n")
log = logging.getLogger("relink-docs")


def split_code(text):
    """Yields (is code, piece) over the whole text: fenced blocks and inline code spans are code."""
    prose, fence = [], None
    for line in text.splitlines(keepends=True):
        m = FENCE.match(line)
        if fence is None:
            if m and not (m.group(1)[0] == "`" and "`" in m.group(2)):
                yield from split_spans("".join(prose))
                prose, fence, block = [], m.group(1), [line]
            else:
                prose.append(line)
            continue
        block.append(line)
        # Closed by the same character, at least as many of them, and nothing after.
        if m and m.group(1)[0] == fence[0] and len(m.group(1)) >= len(fence) and not m.group(2).strip():
            yield True, "".join(block)
            fence = None
    if fence is not None:
        yield True, "".join(block)  # never closed: code to the end
    yield from split_spans("".join(prose))


def split_spans(text):
    """An inline span opens with a run of backticks and closes at the next run of the same length in its paragraph."""
    pos = start = 0
    while True:
        opened = text.find("`", pos)
        if opened < 0:
            break
        after = opened
        while after < len(text) and text[after] == "`":
            after += 1
        blank = BLANK_LINE.search(text, after)
        closed = re.compile(r"(?<!`)`{%d}(?!`)" % (after - opened)).search(text, after, blank.start() if blank else len(text))
        if not closed:
            pos = after  # no partner: plain text
            continue
        yield False, text[start:opened]
        yield True, text[opened:closed.end()]
        pos = start = closed.end()
    yield False, text[start:]


def relink(pkg, ref, origins):
    changed = 0
    pkg = os.path.realpath(pkg)
    for dirpath, dirs, files in os.walk(pkg):
        dirs[:] = [d for d in dirs if not d.endswith(".app")]
        for f in files:
            if not f.endswith(".md"):
                continue
            path = os.path.join(dirpath, f)
            rel = os.path.relpath(path, pkg).replace(os.sep, "/")
            origin = origins.get(rel, rel)

            def fix(m):
                nonlocal changed
                target = m.group(2)
                if re.match(r"[a-zA-Z][\w+.-]*:|#|/", target):
                    return m.group(0)
                file, _, frag = target.partition("#")
                # Shipped only if it exists inside the package: the build directory around it is not in the archive.
                cand = os.path.realpath(os.path.join(dirpath, file))
                if os.path.exists(cand) and os.path.commonpath([pkg, cand]) == pkg:
                    return m.group(0)
                repo_path = posixpath.normpath(posixpath.join(posixpath.dirname(origin), file))
                if repo_path == ".." or repo_path.startswith(("../", "/")):
                    log.warning("%s: link %s climbs above the repository; left as written", rel, target)
                    return m.group(0)
                changed += 1
                return f"{m.group(1)}{REPO}/{ref}/{repo_path}{'#' + frag if frag else ''}{m.group(3)}"

            text = open(path, encoding="utf-8").read()
            # Leave code spans and fenced blocks alone.
            new = "".join(p if code else LINK.sub(fix, p) for code, p in split_code(text))
            if new != text:
                with open(path, "w", encoding="utf-8") as fh:
                    fh.write(new)
    return changed


def main(argv):
    if len(argv) < 3:
        print(__doc__.strip().split("\n\n")[1], file=sys.stderr)
        return 2
    origins = dict(a.split("=", 1) for a in argv[3:])
    n = relink(argv[1], argv[2], origins)
    print(f"relink-docs: {n} link(s) pointed at {REPO}/{argv[2]}/")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
