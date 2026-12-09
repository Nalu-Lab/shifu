#!/usr/bin/env python3
"""Tests for encode-portraits.py: it never writes a lossy portrait over a lossless master.

    python3 scripts/test_encode_portraits.py
"""
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "encode-portraits.py")
spec = importlib.util.spec_from_file_location("encode_portraits", SCRIPT)
ep = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ep)
MASTERS = ("orange-pointed-long-green.webp", "orange-pointed-green-face.webp")


def run(*args):
    return subprocess.run([sys.executable, SCRIPT, *args], capture_output=True, text=True)


class RefuseOverwriteTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.masters = os.path.join(self.tmp.name, "masters")
        os.mkdir(self.masters)
        for name in MASTERS:
            with open(os.path.join(self.masters, name), "wb") as f:
                f.write(b"lossless master " + name.encode())

    def tearDown(self):
        self.tmp.cleanup()

    def assertRefusedAndUntouched(self, result):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("refusing to write", result.stderr)
        for name in MASTERS:
            with open(os.path.join(self.masters, name), "rb") as f:
                self.assertEqual(f.read(), b"lossless master " + name.encode())

    def test_same_folder(self):
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", self.masters))

    def test_same_folder_spelled_differently(self):
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", self.masters + "/./"))

    def test_symlinked_folder(self):
        link = os.path.join(self.tmp.name, "link")
        os.symlink(self.masters, link)
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", link))
        self.assertRefusedAndUntouched(run("--from", link, "--out", self.masters))

    def test_output_file_linked_to_a_master(self):
        out = os.path.join(self.tmp.name, "out")
        os.mkdir(out)
        os.symlink(os.path.join(self.masters, MASTERS[1]), os.path.join(out, MASTERS[1]))
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", out))

    def test_output_file_hard_linked_to_a_master(self):
        out = os.path.join(self.tmp.name, "out")
        os.mkdir(out)
        os.link(os.path.join(self.masters, MASTERS[0]), os.path.join(out, MASTERS[0]))
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", out))

    def assertRefusedBeforeWriting(self, out):
        before = sorted(os.listdir(out))
        self.assertRefusedAndUntouched(run("--from", self.masters, "--out", out))
        self.assertEqual(sorted(os.listdir(out)), before)

    def test_output_file_linked_to_another_master(self):
        out = os.path.join(self.tmp.name, "out")
        os.mkdir(out)
        # out/A -> src/B: writing portrait A would replace master B.
        os.symlink(os.path.join(self.masters, MASTERS[1]), os.path.join(out, MASTERS[0]))
        self.assertRefusedBeforeWriting(out)

    def test_output_file_hard_linked_to_another_master(self):
        out = os.path.join(self.tmp.name, "out")
        os.mkdir(out)
        os.link(os.path.join(self.masters, MASTERS[0]), os.path.join(out, MASTERS[1]))
        self.assertRefusedBeforeWriting(out)


class WriteOutputTest(unittest.TestCase):
    """write_output on its own, as if the guard had missed a link: the link is replaced, its target keeps its bytes."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.master = os.path.join(self.tmp.name, "master.webp")
        with open(self.master, "wb") as f:
            f.write(b"lossless master")
        self.out = os.path.join(self.tmp.name, "out")
        os.mkdir(self.out)
        self.dest = os.path.join(self.out, "portrait.webp")

    def tearDown(self):
        self.tmp.cleanup()

    def produce(self, path):
        with open(path, "wb") as f:
            f.write(b"lossy portrait")

    def assertReplaced(self):
        with open(self.master, "rb") as f:
            self.assertEqual(f.read(), b"lossless master")
        self.assertFalse(os.path.islink(self.dest))
        with open(self.dest, "rb") as f:
            self.assertEqual(f.read(), b"lossy portrait")
        self.assertEqual(os.listdir(self.out), ["portrait.webp"])

    def test_symlinked_output_is_replaced_not_written_through(self):
        os.symlink(self.master, self.dest)
        ep.write_output(self.dest, self.produce)
        self.assertReplaced()

    def test_hard_linked_output_is_replaced_not_written_through(self):
        os.link(self.master, self.dest)
        ep.write_output(self.dest, self.produce)
        self.assertReplaced()

    def test_failed_encode_leaves_no_temporary_file_and_the_old_output(self):
        with open(self.dest, "wb") as f:
            f.write(b"old portrait")

        def fail(path):
            with open(path, "wb") as f:
                f.write(b"half")
            raise RuntimeError("cwebp failed")

        with self.assertRaises(RuntimeError):
            ep.write_output(self.dest, fail)
        self.assertEqual(os.listdir(self.out), ["portrait.webp"])
        with open(self.dest, "rb") as f:
            self.assertEqual(f.read(), b"old portrait")


@unittest.skipUnless(importlib.util.find_spec("PIL") and shutil.which("cwebp"), "needs Pillow and cwebp")
class EncodeTest(unittest.TestCase):
    def test_separate_output_folder_is_written(self):
        from PIL import Image

        with tempfile.TemporaryDirectory() as tmp:
            masters, out = os.path.join(tmp, "masters"), os.path.join(tmp, "out")
            os.mkdir(masters)
            Image.new("RGBA", (384, 432), (200, 120, 40, 255)).save(os.path.join(masters, MASTERS[0]), lossless=True)
            Image.new("RGBA", (256, 256), (200, 120, 40, 128)).save(os.path.join(masters, MASTERS[1]), lossless=True)
            before = {n: open(os.path.join(masters, n), "rb").read() for n in MASTERS}
            result = run("--from", masters, "--out", out)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(Image.open(os.path.join(out, MASTERS[0])).size, (272, 306))
            self.assertEqual(Image.open(os.path.join(out, MASTERS[1])).size, (96, 96))
            self.assertEqual(before, {n: open(os.path.join(masters, n), "rb").read() for n in MASTERS})


if __name__ == "__main__":
    unittest.main()
