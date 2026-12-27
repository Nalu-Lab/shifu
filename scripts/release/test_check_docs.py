#!/usr/bin/env python3
"""Tests for the part of check-docs.py that reads the guides: which texts let someone lose what they have.

    python3 scripts/release/test_check_docs.py
"""
import importlib.util
import os
import sys
import unittest

sys.dont_write_bytecode = True  # no __pycache__ next to the release scripts
spec = importlib.util.spec_from_file_location("check_docs", os.path.join(os.path.dirname(os.path.abspath(__file__)), "check-docs.py"))
cd = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cd)

LINK = "**With an older Shifu on this Mac,** do what [Upgrading](INSTALL.md#upgrading) lists.\n\n"
COPY = '[ ! -e "$HOME/.cargo/bin/shifu" ] || cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%s)" &&\n'
CARGO = 'cargo install --path . --root "$HOME/.cargo"'


class GuideFaults(unittest.TestCase):
    def lines(self, text):
        return [n for n, _ in cd.guide_faults(text)]

    def test_texts_that_lose_something(self):
        for text in ["Then quit Shifu.", "先退出 Shifu。", "更新以后重新载入手机网页。", LINK + "## Next\nThen quit Shifu.",
                     "Then restart the Mac.", "Have Shifu restart this agent.", "然后重启 Mac。",
                     LINK + CARGO, LINK + "# shifu.before- is a copy\n" + CARGO, LINK + COPY.replace(" &&", "") + CARGO, LINK + COPY + "cargo install --path . --force",
                     LINK + 'install -m 755 bin/shifu "$HOME/.cargo/bin/shifu"']:
            self.assertTrue(self.lines(text), text)

    def test_texts_that_do_not(self):
        for text in [LINK + "Then quit Shifu.", "Do not quit Shifu for this.", "这时不用退出 Shifu。", "Reload the page in Chrome.", "在 Chrome 里重新载入页面。",
                     "Send what you typed in its input box first; it is not kept.\n\nThen restart the Mac.", "先把输入框里的字发出去，再重启 Mac。",
                     LINK + COPY + CARGO]:
            self.assertEqual(self.lines(text), [], text)


if __name__ == "__main__":
    unittest.main()
