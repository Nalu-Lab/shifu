#!/usr/bin/env python3
"""Re-encode the painted cat portraits (app/src/assets/cats/painted) from their lossless masters.

The app draws a full portrait at most 152x152 CSS pixels (object-fit: contain, so 135x152 for the 8:9 painting:
.cat-editor-portrait in botpicker.css, a popover outside the zoomed sidebar) and a face at most 48x48 (32 px in the
sidebar's 我的 Bot grid, style.css .resident-section, times the 150% sidebar text size; 40 px in the bot picker,
28 px in the header). At device pixel ratio 2 that is 270x304 and 96x96, so the files are stored at 272x306 and
96x96, as lossy WebP with lossy alpha. app/tests/cat-portraits.test.mjs holds the sizes and the byte budget.

The masters (lossless, 384x432 and 256x256) are not in the tree any more; they are read from git at MASTERS_REV, the
last commit that had them, unless --from names a folder of them. The script refuses to run when an output file would
be one of those masters (the same folder, or a link to it), so a lossy file never replaces its lossless source.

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
    """The output paths that are the same file as a master in src, links followed: writing one would replace it."""
    names = master_names(src)
    if os.path.isdir(out) and os.path.samefile(src, out):
        return [os.path.join(out, name) for name in names]
    hits = []
    for name in names:
        target = os.path.join(out, name)
        if os.path.exists(target) and os.path.samefile(target, os.path.join(src, name)):
            hits.append(target)
    return hits


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--from", dest="src", help="folder of lossless masters (default: git at MASTERS_REV)")
    p.add_argument("--rev", default=MASTERS_REV, help="git revision that has the masters")
    p.add_argument("--out", default=os.path.join(ROOT, PAINTED), help="output folder (default: the app's)")
    a = p.parse_args()
    if a.src:
        hits = overwritten_masters(a.src, a.out)
        if hits:
            sys.exit(f"encode-portraits: refusing to write {len(hits)} file(s) over the masters they are made from "
                     f"(--out is --from, or links to its files), e.g. {hits[0]}. Choose another --out.")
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
            subprocess.run(["cwebp", *CWEBP, png, "-o", os.path.join(a.out, name)], check=True)
            count += 1
    print(f"{count} portraits written to {a.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
