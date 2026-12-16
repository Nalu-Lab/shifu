"""Tests for scripts/dev/clippy.sh: it pins an exact Rust release, and CI runs it inside the CLI job.
Run: python3 scripts/dev/test_dev_scripts.py"""

import os
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEV = ROOT / "scripts" / "dev"


class ClippyPin(unittest.TestCase):
    def test_clippy_script_pins_an_exact_toolchain(self):
        text = (DEV / "clippy.sh").read_text()
        self.assertRegex(text, r"(?m)^toolchain=\d+\.\d+\.\d+$", "clippy.sh must name an exact Rust release")
        self.assertIn("-D warnings", text)

    def test_ci_runs_the_pinned_clippy_inside_the_cli_job(self):
        workflow = (ROOT / ".github" / "workflows" / "checks.yml").read_text()
        # The job "CLI (cargo test)" runs from `cli:` to the next job; clippy must be one of its steps, not a new
        # job (AGENTS.md counts the four required checks).
        job = re.search(r"(?ms)^  cli:\n(.*?)(?=^  \S)", workflow)
        self.assertIsNotNone(job, "no cli job in checks.yml")
        self.assertRegex(job.group(1), r"(?m)^      - run: scripts/dev/clippy\.sh$")
        jobs = re.findall(r"(?m)^  ([a-z][a-z0-9-]*):$", workflow.split("\njobs:\n", 1)[1])
        self.assertEqual(jobs, ["supervision", "cli", "cli-macos", "app", "web"])

    def test_clippy_script_is_executable(self):
        self.assertTrue(os.access(DEV / "clippy.sh", os.X_OK))


if __name__ == "__main__":
    unittest.main()
