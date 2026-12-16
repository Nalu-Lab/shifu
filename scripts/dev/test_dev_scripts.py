"""Tests for the local test setup in scripts/dev: clippy is pinned and run by CI, and the remote crypto module is
built only when it is missing or stale. Run: python3 scripts/dev/test_dev_scripts.py"""

import os
import re
import shutil
import subprocess
import tempfile
import time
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


class RemoteCrypto(unittest.TestCase):
    """remote-crypto.sh in a copy of the repository's layout, with a stand-in for build-remote-crypto.sh that only
    writes the two files and counts its runs."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="setup-crypto-test."))
        self.addCleanup(shutil.rmtree, self.tmp)
        (self.tmp / "scripts" / "dev").mkdir(parents=True)
        shutil.copy(DEV / "remote-crypto.sh", self.tmp / "scripts" / "dev" / "remote-crypto.sh")
        crypto = self.tmp / "remote" / "crypto"
        (crypto / "src").mkdir(parents=True)
        (crypto / "src" / "lib.rs").write_text("// source\n")
        (crypto / "Cargo.toml").write_text("")
        (crypto / "Cargo.lock").write_text("")
        (self.tmp / "scripts" / "build-remote-crypto.sh").write_text(
            "set -e\n"
            'root=$(cd "$(dirname "$0")/.." && pwd)\n'
            'mkdir -p "$root/remote/crypto/pkg"\n'
            'touch "$root/remote/crypto/pkg/shifu_channel.js" "$root/remote/crypto/pkg/shifu_channel_bg.wasm" '
            '"$root/remote/crypto/pkg/shifu_channel.d.ts"\n'
            'echo run >> "$root/builds"\n'
        )
        self.age(crypto / "src" / "lib.rs", crypto / "Cargo.toml", crypto / "Cargo.lock",
                 self.tmp / "scripts" / "build-remote-crypto.sh")

    def age(self, *paths):
        old = time.time() - 3600
        for p in paths:
            os.utime(p, (old, old))

    def run_script(self):
        subprocess.run(["sh", str(self.tmp / "scripts" / "dev" / "remote-crypto.sh")], check=True,
                       capture_output=True)
        builds = self.tmp / "builds"
        return len(builds.read_text().splitlines()) if builds.exists() else 0

    def test_builds_when_missing_and_not_again_when_up_to_date(self):
        self.assertEqual(self.run_script(), 1)
        self.assertEqual(self.run_script(), 1)

    def test_builds_again_when_a_source_is_newer(self):
        self.assertEqual(self.run_script(), 1)
        self.age(self.tmp / "remote" / "crypto" / "pkg" / "shifu_channel_bg.wasm")
        (self.tmp / "remote" / "crypto" / "src" / "lib.rs").write_text("// changed\n")
        self.assertEqual(self.run_script(), 2)

    def test_builds_again_when_only_the_glue_file_is_stale(self):
        self.assertEqual(self.run_script(), 1)
        self.age(self.tmp / "remote" / "crypto" / "pkg" / "shifu_channel.js")
        old = time.time() - 1800
        os.utime(self.tmp / "remote" / "crypto" / "src" / "lib.rs", (old, old))
        self.assertEqual(self.run_script(), 2)

    def test_builds_when_one_of_the_files_is_gone(self):
        self.assertEqual(self.run_script(), 1)
        (self.tmp / "remote" / "crypto" / "pkg" / "shifu_channel.js").unlink()
        self.assertEqual(self.run_script(), 2)
        (self.tmp / "remote" / "crypto" / "pkg" / "shifu_channel.d.ts").unlink()
        self.assertEqual(self.run_script(), 3)


class CheckAll(unittest.TestCase):
    def test_the_build_never_writes_into_app_dist(self):
        text = (DEV / "check-all.sh").read_text()
        self.assertNotIn("npm run build", text)
        self.assertIn('vite build --outDir "$HOME/dist"', text)


class Entrypoints(unittest.TestCase):
    def test_the_documented_scripts_are_executable(self):
        for name in ("check-all.sh", "browser-tests.sh", "clippy.sh", "remote-crypto.sh", "isolated-test.sh"):
            self.assertTrue(os.access(DEV / name, os.X_OK), name)


class BrowserRunner(unittest.TestCase):
    def run_runner(self, *args, home=None, tmux=None):
        env = dict(os.environ)
        if home is not None:
            env["HOME"] = home
        if tmux is not None:
            env["TMUX_TMPDIR"] = tmux
        return subprocess.run([str(DEV / "browser-tests.sh"), *args], capture_output=True, text=True, env=env)

    def test_a_job_count_that_is_not_a_positive_number_is_refused(self):
        for bad in (["--jobs", "0"], ["--jobs", "x"], ["--jobs"], ["--other"]):
            # Refused inside the isolated run, before any server or test starts.
            self.assertEqual(self.run_runner(*bad).returncode, 2, bad)

    def test_an_incomplete_node_modules_is_left_alone(self):
        # Inside a real-looking isolated environment, web/node_modules is a link to a folder of someone else's
        # without playwright-core. The runner must stop without calling npm (a stand-in that records calls) and
        # without touching that folder.
        scratch = Path(tempfile.mkdtemp(prefix="setup-browser-test."))
        self.addCleanup(shutil.rmtree, scratch)
        (scratch / "scripts" / "dev").mkdir(parents=True)
        runner = scratch / "scripts" / "dev" / "browser-tests.sh"
        shutil.copy(DEV / "browser-tests.sh", runner)
        shared = scratch / "shared"
        shared.mkdir()
        (shared / "keep").write_text("mine")
        (scratch / "web").mkdir()
        (scratch / "web" / "node_modules").symlink_to(shared)
        bin_dir = scratch / "bin"
        bin_dir.mkdir()
        calls = scratch / "npm-calls"
        (bin_dir / "npm").write_text(f'#!/bin/sh\necho "$@" >> "{calls}"\n')
        (bin_dir / "npm").chmod(0o755)
        iso = scratch / "shifu-iso.fake"
        (iso / "user").mkdir(parents=True)
        env = dict(os.environ, HOME=str(iso / "user"), SHIFU_HOME=str(iso / "home"), TMUX_TMPDIR="/tmp/shifu-tmux.fake",
                   PATH=f"{bin_dir}:{os.environ['PATH']}")
        r = subprocess.run([str(runner)], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 1, r.stderr)
        self.assertIn("run npm ci there yourself", r.stderr)
        self.assertFalse(calls.exists())
        self.assertEqual([p.name for p in shared.iterdir()], ["keep"])

    def test_it_runs_itself_through_isolated_test_whatever_it_is_given(self):
        # A copy of the runner beside a stand-in isolated-test.sh that only records that it ran, and with what. A HOME
        # that only looks like the isolated one (SHIFU_HOME not beside it), and the old --isolated flag, are not
        # trusted: the runner hands itself to the wrapper. Nothing is written to the HOME given here.
        scratch = Path(tempfile.mkdtemp(prefix="setup-browser-test."))
        self.addCleanup(shutil.rmtree, scratch)
        (scratch / "scripts" / "dev").mkdir(parents=True)
        runner = scratch / "scripts" / "dev" / "browser-tests.sh"
        shutil.copy(DEV / "browser-tests.sh", runner)
        record = scratch / "wrapper-ran"
        wrapper = scratch / "scripts" / "dev" / "isolated-test.sh"
        wrapper.write_text(f'#!/bin/sh\nprintf "%s\\n" "$@" > "{record}"\n')
        for script in (runner, wrapper):
            script.chmod(0o755)
        fake = scratch / "shifu-iso.fake" / "user"
        fake.mkdir(parents=True)
        env = dict(os.environ, HOME=str(fake), TMUX_TMPDIR="/tmp/shifu-tmux.fake", SHIFU_HOME=str(scratch / "elsewhere"))
        r = subprocess.run([str(runner), "--isolated", "--jobs", "3"], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(record.read_text().splitlines(), [str(runner), "--isolated", "--jobs", "3"])
        self.assertEqual(list(fake.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
