#!/usr/bin/env python3
"""Tests for relink-docs.py: which links in a package stay relative and which go to GitHub.

    python3 scripts/release/test_relink_docs.py
"""
import importlib.util
import os
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True  # no __pycache__ next to the release scripts
HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("relink_docs", os.path.join(HERE, "relink-docs.py"))
rd = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rd)

REF = "remote-v1.2.3-preview.1"
BLOB = f"https://github.com/Nalu-Lab/shifu/blob/{REF}"


class RelinkTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.pkg = self.tmp.name
        os.makedirs(os.path.join(self.pkg, "docs", "images"))
        self.write("docs/STEPFUN.md", "# StepFun\n")
        self.write("docs/images/shot.png", "")

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, rel, text):
        with open(os.path.join(self.pkg, rel), "w", encoding="utf-8") as fh:
            fh.write(text)

    def read(self, rel):
        with open(os.path.join(self.pkg, rel), encoding="utf-8") as fh:
            return fh.read()

    def relink(self, rel, text, origins=None):
        self.write(rel, text)
        changed = rd.relink(self.pkg, REF, origins or {})
        return self.read(rel), changed

    def test_target_in_package_is_kept(self):
        out, changed = self.relink("docs/GUIDE.md", "See [StepFun](STEPFUN.md#english).\n")
        self.assertEqual(out, "See [StepFun](STEPFUN.md#english).\n")
        self.assertEqual(changed, 0)

    def test_missing_target_goes_to_github_at_the_ref_with_its_anchor(self):
        out, changed = self.relink("docs/GUIDE.md", "[Back](../README.md) · [Qwen](QWEN.md#english)\n")
        self.assertEqual(out, f"[Back]({BLOB}/README.md) · [Qwen]({BLOB}/docs/QWEN.md#english)\n")
        self.assertEqual(changed, 2)

    def test_anchor_only_link_is_kept(self):
        out, changed = self.relink("docs/GUIDE.md", "[Up](#upgrading)\n")
        self.assertEqual(out, "[Up](#upgrading)\n")
        self.assertEqual(changed, 0)

    def test_external_url_is_kept(self):
        text = "[Release](https://github.com/Nalu-Lab/shifu/releases) and [mail](mailto:a@example.com)\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, text)
        self.assertEqual(changed, 0)

    def test_images_follow_the_same_rule(self):
        out, changed = self.relink("docs/GUIDE.md", "![here](images/shot.png) ![gone](images/demo.gif)\n")
        self.assertEqual(out, f"![here](images/shot.png) ![gone]({BLOB}/docs/images/demo.gif)\n")
        self.assertEqual(changed, 1)

    def test_renamed_file_resolves_from_its_repo_path(self):
        out, _ = self.relink("使用说明.md", "[English](REMOTE-RELAY.md)\n", {"使用说明.md": "docs/REMOTE-RELAY.zh-CN.md"})
        self.assertEqual(out, f"[English]({BLOB}/docs/REMOTE-RELAY.md)\n")

    def test_code_is_left_alone_and_apps_are_not_entered(self):
        text = "`[x](gone.md)`\n\n```\n[y](gone.md)\n```\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, text)
        os.makedirs(os.path.join(self.pkg, "Shifu.app"))
        self.write("Shifu.app/NOTE.md", "[z](gone.md)\n")
        rd.relink(self.pkg, REF, {})
        self.assertEqual(self.read("Shifu.app/NOTE.md"), "[z](gone.md)\n")
        self.assertEqual(changed, 0)

    def test_file_beside_the_package_does_not_count_as_shipped(self):
        # The package is staged inside a build directory; a README next to it is not in the archive.
        pkg = os.path.join(self.pkg, "stage")
        os.makedirs(os.path.join(pkg, "docs"))
        self.write("README.md", "# on the build host only\n")
        self.write("stage/doc.md", "[back](../README.md)\n")
        self.write("stage/docs/GUIDE.md", "[back](../../README.md) [doc](../doc.md)\n")
        changed = rd.relink(pkg, REF, {"doc.md": "docs/doc.md", "docs/GUIDE.md": "docs/guides/GUIDE.md"})
        self.assertEqual(self.read("stage/doc.md"), f"[back]({BLOB}/README.md)\n")
        self.assertEqual(self.read("stage/docs/GUIDE.md"), f"[back]({BLOB}/README.md) [doc](../doc.md)\n")
        self.assertEqual(changed, 2)

    def test_package_given_through_a_symlink_or_with_dots_still_keeps_its_own_links(self):
        link = os.path.join(self.pkg, "alias")
        os.symlink(os.path.join(self.pkg, "docs"), link)
        self.write("docs/GUIDE.md", "[StepFun](STEPFUN.md) [same](./images/../STEPFUN.md)\n")
        changed = rd.relink(os.path.join(link, "images", ".."), REF, {"GUIDE.md": "docs/GUIDE.md"})
        self.assertEqual(self.read("docs/GUIDE.md"), "[StepFun](STEPFUN.md) [same](./images/../STEPFUN.md)\n")
        self.assertEqual(changed, 0)

    def test_link_that_leaves_the_package_through_a_symlink_goes_to_github(self):
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        with open(os.path.join(outside.name, "NOTES.md"), "w", encoding="utf-8") as fh:
            fh.write("# not shipped\n")
        os.symlink(outside.name, os.path.join(self.pkg, "docs", "extra"))
        out, changed = self.relink("docs/GUIDE.md", "[notes](extra/NOTES.md)\n")
        self.assertEqual(out, f"[notes]({BLOB}/docs/extra/NOTES.md)\n")
        self.assertEqual(changed, 1)

    def test_link_climbing_above_the_repository_is_left_as_written(self):
        text = "[up](../../elsewhere/README.md) [root](../README.md) [top](../../README.md#x)\n"
        with self.assertLogs("relink-docs", level="WARNING") as logs:
            out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, f"[up](../../elsewhere/README.md) [root]({BLOB}/README.md) [top](../../README.md#x)\n")
        self.assertNotIn(f"{REF}/..", out)
        self.assertEqual(changed, 1)
        self.assertEqual(len(logs.records), 2)
        self.assertIn("docs/GUIDE.md", logs.output[0])

    def test_four_backtick_fence_holds_a_three_backtick_one(self):
        text = "[a](gone.md)\n\n````md\n```\n[b](gone.md)\n```\n[c](gone.md)\n````\n\n[d](gone.md) `[e](gone.md)`\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        gone = f"{BLOB}/docs/gone.md"
        self.assertEqual(out, f"[a]({gone})\n\n````md\n```\n[b](gone.md)\n```\n[c](gone.md)\n````\n\n[d]({gone}) `[e](gone.md)`\n")
        self.assertEqual(changed, 2)

    def test_tilde_fence_is_code_and_ends_only_at_tildes(self):
        text = "~~~\n[a](gone.md)\n```\n[b](gone.md)\n~~~\n[c](gone.md)\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, f"~~~\n[a](gone.md)\n```\n[b](gone.md)\n~~~\n[c]({BLOB}/docs/gone.md)\n")
        self.assertEqual(changed, 1)

    def test_fence_in_a_list_or_quote_and_one_never_closed(self):
        text = "- step\n\n    ```sh\n    [a](gone.md)\n    ```\n\n> ```\n> [b](gone.md)\n> ```\n\n[c](gone.md)\n\n```\n[d](gone.md)\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, text.replace("[c](gone.md)", f"[c]({BLOB}/docs/gone.md)"))
        self.assertEqual(changed, 1)

    def test_double_backtick_span_is_code_and_the_rest_of_the_file_is_still_prose(self):
        text = "Write ``[a](gone.md) with a ` inside`` then [b](gone.md), ``` [c](gone.md) ``` and [d](gone.md).\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        gone = f"{BLOB}/docs/gone.md"
        self.assertEqual(out, f"Write ``[a](gone.md) with a ` inside`` then [b]({gone}), ``` [c](gone.md) ``` and [d]({gone}).\n")
        self.assertEqual(changed, 2)

    def test_backtick_without_a_partner_is_plain_text(self):
        text = "A lone ` here, [a](gone.md).\n\nNext `paragraph` [b](gone.md) and `` unmatched [c](gone.md) `.\n"
        out, changed = self.relink("docs/GUIDE.md", text)
        self.assertEqual(out, text.replace("gone.md", f"{BLOB}/docs/gone.md"))
        self.assertEqual(changed, 3)


if __name__ == "__main__":
    unittest.main()
