"""Tests for scripts/dev/clippy.sh: it pins an exact Rust release, and CI runs it inside the CLI job. And the desktop
app's Rust (app/src-tauri) is compiled by a job that runs on pull requests.
Run: python3 scripts/dev/test_dev_scripts.py"""

import os
import re
import shutil
import subprocess
import tempfile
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


class AppCrateCheck(unittest.TestCase):
    """The desktop app's Rust (app/src-tauri) is compiled by a job that runs on pull requests (#476)."""

    def test_the_desktop_job_compiles_the_app_crate_on_pull_requests(self):
        workflow = (ROOT / ".github" / "workflows" / "checks.yml").read_text()
        job = re.search(r"(?ms)^  app:\n(.*?)(?=^  \S)", workflow)
        self.assertIsNotNone(job, "no app job in checks.yml")
        job = job.group(1)
        # The job runs for pull requests, and its steps run in app/.
        self.assertRegex(job, r"(?m)^    if: github\.event_name != 'schedule'$")
        self.assertRegex(job, r"(?m)^        working-directory: app$")
        # Built as the app, not only as its tests: a test-only helper that production code calls compiles under
        # cfg(test) (#470). --all-targets checks both.
        self.assertRegex(job, r"(?m)^      - run: cargo check --locked --all-targets --manifest-path src-tauri/Cargo\.toml$")
        self.assertRegex(job, r"(?m)^      - run: cargo test --locked --no-run --manifest-path src-tauri/Cargo\.toml$")
        self.assertRegex(job, r"(?m)^            app/src-tauri$", "the app crate's build is not cached")


FAKE_TOOL = """#!/bin/sh
echo "$(basename "$0") $1 RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-} $*" >> "$CALLS"
"""


class ClippyRunsThePinnedToolchain(unittest.TestCase):
    """clippy.sh with stand-ins: a rustup that answers `which` with a toolchain folder of fakes, and in CARGO_HOME/bin a
    competing cargo, cargo-clippy and clippy-driver, as rustup installs its proxies. Only the pinned one may run."""

    def test_the_pinned_cargo_clippy_runs_and_not_the_proxy(self):
        tmp = Path(tempfile.mkdtemp(prefix="clippy-pin-test."))
        self.addCleanup(shutil.rmtree, tmp)
        pinned, proxies, path = tmp / "toolchain" / "bin", tmp / "cargo-home" / "bin", tmp / "path"
        for d in (pinned, proxies, path):
            d.mkdir(parents=True)
        for d in (pinned, proxies):
            for name in ("cargo", "cargo-clippy", "clippy-driver"):
                (d / name).write_text(FAKE_TOOL.replace("$(basename", f"{d.parent.name}:$(basename"))
                (d / name).chmod(0o755)
        toolchain = re.search(r"(?m)^toolchain=(\S+)$", (DEV / "clippy.sh").read_text()).group(1)
        # Only `which` for the pinned release answers; anything else is recorded and fails the run.
        (path / "rustup").write_text(f"""#!/bin/sh
if [ "$1 $2 $3" = "which --toolchain {toolchain}" ]; then echo "{pinned}/$4"; exit 0; fi
echo "rustup $*" >> "$CALLS"; exit 1
""")
        (path / "rustup").chmod(0o755)
        calls = tmp / "calls"
        env = {"PATH": f"{proxies}:{path}:/usr/bin:/bin", "CARGO_HOME": str(tmp / "cargo-home"), "CALLS": str(calls),
               "HOME": str(tmp), "CDPATH": "."}
        r = subprocess.run([str(DEV / "clippy.sh")], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        lines = calls.read_text().splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertTrue(lines[0].startswith(f"toolchain:cargo-clippy clippy RUSTUP_TOOLCHAIN={toolchain} "), lines)
        self.assertIn(f"--manifest-path {ROOT}/Cargo.toml", lines[0])


if __name__ == "__main__":
    unittest.main()
