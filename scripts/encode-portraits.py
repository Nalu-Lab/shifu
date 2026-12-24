#!/usr/bin/env python3
"""Re-encode the painted cat portraits (app/src/assets/cats/painted) from their lossless masters.

The app draws a full portrait at most 152x152 CSS pixels (object-fit: contain, so 135x152 for the 8:9 painting:
.cat-editor-portrait in botpicker.css, a popover outside the zoomed sidebar) and a face at most 40x40 (in the bot
picker; 28 px in the header, 24 px in the icon strip, style.css .resident-portrait). At device pixel ratio 2 that is
270x304 and 80x80; the files are stored at 272x306 and 96x96 (the sidebar drew a face at up to 48 px before the bots
moved to the strip), as lossy WebP with lossy alpha. app/tests/cat-portraits.test.mjs holds the sizes and the byte
budget.

The masters (lossless, 384x432 and 256x256) are not in the tree any more; they are read from git at MASTERS_REV, the
last commit that had them, unless --from names a folder of them. The script refuses to run when an output file would
be any of those masters (the same folder, or a link to one), and replaces outputs instead of writing through them, so
a lossy file never replaces a lossless source.

Needs Pillow (resizing, in premultiplied alpha) and cwebp (libwebp's encoder):
    python3 -m venv /tmp/pv && /tmp/pv/bin/pip install pillow    # or any Python with Pillow
    brew install webp
    /tmp/pv/bin/python scripts/encode-portraits.py
"""
import argparse
import io
import os
import subprocess
import sys
import tarfile
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PAINTED = "app/src/assets/cats/painted"
MASTERS_REV = "94e48a20b75eb004e02143e8c739d2acbe99e209"
FULL = (272, 306)
FACE = (96, 96)
CWEBP = ["-q", "85", "-alpha_q", "90", "-m", "6", "-sharp_yuv", "-metadata", "none", "-quiet"]


def masters_from_git(rev):
    tar = subprocess.run(["git", "-C", ROOT, "archive", "--format=tar", rev, PAINTED], check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(tar)) as t:
        for m in t.getmembers():
            if m.isfile() and m.name.endswith(".webp"):
                yield os.path.basename(m.name), t.extractfile(m).read()


def master_names(path):
    return sorted(name for name in os.listdir(path) if name.endswith(".webp"))


def masters_from_dir(path):
    for name in master_names(path):
        with open(os.path.join(path, name), "rb") as f:
            yield name, f.read()


def overwritten_masters(src, out):
    """The output paths that are the same file as any master in src, links followed: writing one would replace it.

    Every master's identity (device, inode) is collected first, so out/A.webp linked to src/B.webp counts as well as
    the same folder, a linked folder or a same-name link."""
    names = master_names(src)
    masters = {(st.st_dev, st.st_ino) for st in (os.stat(os.path.join(src, name)) for name in names)}
    hits = []
    for name in names:
        target = os.path.join(out, name)
        if os.path.exists(target):
            st = os.stat(target)
            if (st.st_dev, st.st_ino) in masters:
                hits.append(target)
    return hits


def write_output(dest, produce):
    """Have produce(path) write a new file next to dest, then move it into place. An existing dest (a link included) is
    replaced, never written through, so a link the guard missed cannot carry the write to another file."""
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(dest) or ".", prefix="." + os.path.basename(dest) + ".", suffix=".tmp")
    os.close(fd)
    try:
        produce(tmp)
        mask = os.umask(0)
        os.umask(mask)
        os.chmod(tmp, 0o666 & ~mask)
        os.replace(tmp, dest)
    except BaseException:
        if os.path.lexists(tmp):
            os.unlink(tmp)
        raise


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--from", dest="src", help="folder of lossless masters (default: git at MASTERS_REV)")
    p.add_argument("--rev", default=MASTERS_REV, help="git revision that has the masters")
    p.add_argument("--out", default=os.path.join(ROOT, PAINTED), help="output folder (default: the app's)")
    a = p.parse_args()
    if a.src:
        hits = overwritten_masters(a.src, a.out)
        if hits:
            sys.exit(f"encode-portraits: refusing to write {len(hits)} file(s) over masters in --from (the same folder, "
                     f"or a link to a master), e.g. {hits[0]}. Choose another --out.")
    from PIL import Image  # only needed to encode, so the refusal above works without Pillow

    os.makedirs(a.out, exist_ok=True)
    count = 0
    with tempfile.TemporaryDirectory() as tmp:
        for name, data in masters_from_dir(a.src) if a.src else masters_from_git(a.rev):
            im = Image.open(io.BytesIO(data)).convert("RGBA")
            size = FACE if name.endswith("-face.webp") else FULL
            png = os.path.join(tmp, name[:-5] + ".png")
            # Pillow resizes RGBA in premultiplied alpha, so transparent pixels do not bleed into the edges.
            im.resize(size, Image.LANCZOS).save(png)
            write_output(os.path.join(a.out, name), lambda path: subprocess.run(["cwebp", *CWEBP, png, "-o", path], check=True))
            count += 1
    print(f"{count} portraits written to {a.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
