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
        shutil.copy(DEV / "check-links.sh", self.tmp / "scripts" / "dev" / "check-links.sh")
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

    def test_never_builds_through_a_link_in_pkg(self):
        # The build writes its outputs with plain writes: a link at an output path would have it overwrite the file
        # the link points at. With one output linked to a file of someone else's and another missing, nothing is
        # built and that file is unchanged; the same when pkg itself is a link.
        pkg = self.tmp / "remote" / "crypto" / "pkg"
        pkg.mkdir()
        theirs = self.tmp / "theirs.js"
        theirs.write_text("their file\n")
        (pkg / "shifu_channel.js").symlink_to(theirs)
        r = subprocess.run(["sh", str(self.tmp / "scripts" / "dev" / "remote-crypto.sh")], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("check-links.sh", r.stderr)
        self.assertFalse((self.tmp / "builds").exists())
        self.assertEqual(theirs.read_text(), "their file\n")
        shutil.rmtree(pkg)
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        pkg.symlink_to(elsewhere)
        r = subprocess.run(["sh", str(self.tmp / "scripts" / "dev" / "remote-crypto.sh")], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertFalse((self.tmp / "builds").exists())
        self.assertEqual(list(elsewhere.iterdir()), [])

    def test_never_builds_over_a_hard_linked_output(self):
        pkg = self.tmp / "remote" / "crypto" / "pkg"
        pkg.mkdir()
        theirs = self.tmp / "theirs.js"
        theirs.write_text("their file\n")
        os.link(theirs, pkg / "shifu_channel.js")
        r = subprocess.run(["sh", str(self.tmp / "scripts" / "dev" / "remote-crypto.sh")], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("link", r.stderr)
        self.assertFalse((self.tmp / "builds").exists())
        self.assertEqual(theirs.read_text(), "their file\n")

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
        self.assertIn('--outDir "$HOME/dist"', text)


class DebugFile(unittest.TestCase):
    """Playwright opens DEBUG_FILE for writing, emptying it, as soon as it is loaded."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="setup-debug-file."))
        self.addCleanup(shutil.rmtree, self.tmp)
        self.sentinel = self.tmp / "someone-elses.log"
        self.sentinel.write_text("keep me\n")

    def test_isolated_test_does_not_pass_debug_or_debug_file_on(self):
        env = dict(os.environ, DEBUG="pw:*", DEBUG_FILE=str(self.sentinel))
        out = subprocess.run([str(DEV / "isolated-test.sh"), "env"], capture_output=True, text=True, env=env,
                             check=True).stdout
        names = {line.split("=", 1)[0] for line in out.splitlines() if "=" in line}
        self.assertNotIn("DEBUG_FILE", names)
        self.assertNotIn("DEBUG", names)

    @unittest.skipUnless((ROOT / "web" / "node_modules" / "playwright-core").is_dir(), "needs npm ci in web/")
    def test_loading_playwright_under_isolated_test_leaves_the_file_alone(self):
        env = dict(os.environ, DEBUG_FILE=str(self.sentinel))
        subprocess.run([str(DEV / "isolated-test.sh"), "node", "-e", "require('playwright-core')"],
                       cwd=ROOT / "web", env=env, check=True, capture_output=True)
        self.assertEqual(self.sentinel.read_text(), "keep me\n")


class Allowlist(unittest.TestCase):
    PLANTED = {"TAURI_ANDROID_PROJECT_PATH": "/somewhere/else", "DEBUG_FILE": "/somewhere/else.log", "DEBUG": "pw:*",
               "PWDEBUG": "1", "npm_config_pwdebug": "1", "NODE_OPTIONS": "--require /somewhere/else.js",
               "SELENIUM_REMOTE_URL": "http://example.invalid", "SHIFU_SOCKET": "/somewhere/else.sock"}

    def child_env(self, *flag):
        env = dict(os.environ, **self.PLANTED, CARGO_TARGET_DIR="/tmp/setup-target-x")
        out = subprocess.run([str(DEV / "isolated-test.sh"), *flag, "env"], capture_output=True, text=True, env=env,
                             check=True).stdout
        return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)

    def test_no_planted_variable_reaches_a_child_with_allowlist(self):
        seen = self.child_env("--allowlist")
        for name in self.PLANTED:
            self.assertNotIn(name, seen)
        allowed = {"PATH", "LANG", "TERM", "TMPDIR", "USER", "LOGNAME", "SHELL", "CARGO_HOME", "RUSTUP_HOME",
                   "RUSTUP_TOOLCHAIN", "CARGO_TARGET_DIR", "npm_config_cache", "PLAYWRIGHT_BROWSERS_PATH", "HOME",
                   "TMUX_TMPDIR", "PWD", "SHLVL", "_", "OLDPWD"}
        extra = {k for k in seen if k not in allowed and not k.startswith(("LC_", "SHIFU_"))}
        self.assertEqual(extra, set())
        self.assertIn("/shifu-iso.", seen["HOME"])
        self.assertEqual(seen["CARGO_TARGET_DIR"], "/tmp/setup-target-x")
        self.assertIn("CARGO_HOME", seen)

    def test_without_the_flag_the_caller_keeps_its_own_variables(self):
        seen = self.child_env()
        self.assertEqual(seen.get("TAURI_ANDROID_PROJECT_PATH"), "/somewhere/else")
        self.assertNotIn("DEBUG_FILE", seen)
        self.assertNotIn("SHIFU_SOCKET", seen)

    def test_every_runner_call_to_the_wrapper_uses_the_allowlist(self):
        text = (DEV / "check-all.sh").read_text()
        calls = re.findall(r'"\$iso"( --allowlist)?', text)
        self.assertTrue(calls)
        self.assertTrue(all(calls), "a check-all.sh step runs without --allowlist")
        for name in ("browser-tests.sh", "clippy.sh"):
            for line in (DEV / name).read_text().splitlines():
                if "isolated-test.sh" in line and not line.lstrip().startswith("#"):
                    self.assertIn("isolated-test.sh\" --allowlist", line, (name, line))


LINK_CHECKED = ["app/node_modules/.vite", "app/node_modules/.vite-temp", "app/node_modules/.vitest-cache", "app/dist",
                "app/src-tauri/gen", "remote/crypto/pkg", "target/remote-tools"]


class CheckLinks(unittest.TestCase):
    """scripts/dev/check-links.sh, in a copy of the repository's layout: every folder the local checks or their tools
    write is refused when it is a link, holds a symbolic link, or holds a file with other names; nothing is changed."""

    def layout(self):
        root = Path(tempfile.mkdtemp(prefix="setup-links-test."))
        self.addCleanup(shutil.rmtree, root)
        (root / "scripts" / "dev").mkdir(parents=True)
        for name in ("check-links.sh", "check-all.sh", "browser-tests.sh"):
            shutil.copy(DEV / name, root / "scripts" / "dev" / name)
        theirs = root / "theirs"
        theirs.mkdir()
        (theirs / "keep").write_text("mine\n")
        return root, theirs

    def check(self, root, *args):
        return subprocess.run([str(root / "scripts" / "dev" / "check-links.sh"), *args], capture_output=True, text=True)

    def test_the_script_lists_exactly_these_folders(self):
        text = (DEV / "check-links.sh").read_text()
        listed = re.search(r'set -- (.*?)\nfi', text, re.S).group(1).replace("\\\n", " ").split()
        self.assertEqual(listed, LINK_CHECKED)

    def test_a_clean_layout_passes(self):
        root, _ = self.layout()
        for rel in LINK_CHECKED:
            (root / rel).mkdir(parents=True)
            (root / rel / "plain").write_text("x")
        self.assertEqual(self.check(root).returncode, 0)

    def test_each_kind_of_link_in_each_folder_is_refused(self):
        for rel in LINK_CHECKED:
            for kind in ("folder is a link", "symbolic link inside", "hard link inside"):
                root, theirs = self.layout()
                path = root / rel
                if kind == "folder is a link":
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.symlink_to(theirs)
                elif kind == "symbolic link inside":
                    path.mkdir(parents=True)
                    (path / "deps").symlink_to(theirs)
                else:
                    path.mkdir(parents=True)
                    os.link(theirs / "keep", path / "_metadata.json")
                r = self.check(root)
                self.assertEqual(r.returncode, 1, (rel, kind, r.stderr))
                self.assertIn(rel, r.stderr, (rel, kind))
                self.assertEqual((theirs / "keep").read_text(), "mine\n")
                self.assertEqual([p.name for p in theirs.iterdir()], ["keep"])

    def test_clippy_app_refuses_a_link_in_gen_before_building(self):
        root, theirs = self.layout()
        shutil.copy(DEV / "clippy.sh", root / "scripts" / "dev" / "clippy.sh")
        gen = root / "app" / "src-tauri" / "gen" / "schemas"
        gen.mkdir(parents=True)
        os.link(theirs / "keep", gen / "acl-manifests.json")
        calls = root / "calls"
        bin_dir = root / "bin"
        bin_dir.mkdir()
        # rustup answers the version check (so no install is tried) and records the clippy runs.
        (bin_dir / "rustup").write_text(f'#!/bin/sh\ncase "$*" in *--version*) exit 0;; esac\necho "rustup $*" >> "{calls}"\n')
        (bin_dir / "rustup").chmod(0o755)
        wrapper = root / "scripts" / "dev" / "isolated-test.sh"
        wrapper.write_text(f'#!/bin/sh\necho "wrapper $*" >> "{calls}"\n')
        wrapper.chmod(0o755)
        env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}")
        r = subprocess.run([str(root / "scripts" / "dev" / "clippy.sh"), "--app"], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 1, r.stderr)
        self.assertIn("app/src-tauri/gen holds a link", r.stderr)
        # The CLI crate's clippy ran; the app crate's never started.
        lines = calls.read_text().splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertNotIn("src-tauri", lines[0])
        self.assertEqual((theirs / "keep").read_text(), "mine\n")
        # Without the link, the app crate's clippy goes through the wrapper with --allowlist.
        (gen / "acl-manifests.json").unlink()
        calls.unlink()
        r = subprocess.run([str(root / "scripts" / "dev" / "clippy.sh"), "--app"], capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(any(l.startswith("wrapper --allowlist rustup run") and "src-tauri" in l
                            for l in calls.read_text().splitlines()), calls.read_text())

    def test_both_entry_points_refuse_before_doing_anything(self):
        for entry in ("check-all.sh", "browser-tests.sh"):
            root, theirs = self.layout()
            (root / "app" / "node_modules" / "vitest").mkdir(parents=True)
            (root / "web" / "node_modules" / "playwright-core").mkdir(parents=True)
            (root / "app" / "node_modules" / ".vitest-cache").symlink_to(theirs)
            # A stand-in wrapper and npx/npm that record any call: none may happen.
            calls = root / "calls"
            for name in ("npx", "npm", "cargo", "rustup"):
                stub = root / "bin" / name
                stub.parent.mkdir(exist_ok=True)
                stub.write_text(f'#!/bin/sh\necho {name} >> "{calls}"\n')
                stub.chmod(0o755)
            wrapper = root / "scripts" / "dev" / "isolated-test.sh"
            wrapper.write_text(f'#!/bin/sh\necho wrapper >> "{calls}"\nexec "$@"\n')
            wrapper.chmod(0o755)
            iso = root / "shifu-iso.fake"
            (iso / "user").mkdir(parents=True)
            env = dict(os.environ, HOME=str(iso / "user"), SHIFU_HOME=str(iso / "home"),
                       TMUX_TMPDIR="/tmp/shifu-tmux.fake", PATH=f"{root / 'bin'}:{os.environ['PATH']}")
            r = subprocess.run([str(root / "scripts" / "dev" / entry)], capture_output=True, text=True, env=env)
            self.assertEqual(r.returncode, 1, (entry, r.stderr))
            self.assertIn("app/node_modules/.vitest-cache is a symbolic link", r.stderr)
            self.assertFalse(calls.exists(), (entry, calls.read_text() if calls.exists() else ""))
            self.assertEqual([p.name for p in theirs.iterdir()], ["keep"])


class Entrypoints(unittest.TestCase):
    def test_the_documented_scripts_are_executable(self):
        for name in ("check-all.sh", "browser-tests.sh", "clippy.sh", "remote-crypto.sh", "isolated-test.sh",
                     "check-links.sh"):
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
        shutil.copy(DEV / "check-links.sh", runner.parent / "check-links.sh")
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

    def test_playwright_runs_with_no_debug_file_and_no_inspector(self):
        # Inside a real-looking isolated environment with both packages in place, the first Playwright command (a
        # stand-in npx that records what it was given, then fails to end the run) must see no DEBUG, no DEBUG_FILE,
        # no npm pwdebug setting, and PWDEBUG=0. The file named in DEBUG_FILE is left as it was.
        scratch = Path(tempfile.mkdtemp(prefix="setup-browser-test."))
        self.addCleanup(shutil.rmtree, scratch)
        (scratch / "scripts" / "dev").mkdir(parents=True)
        runner = scratch / "scripts" / "dev" / "browser-tests.sh"
        shutil.copy(DEV / "browser-tests.sh", runner)
        shutil.copy(DEV / "check-links.sh", runner.parent / "check-links.sh")
        (scratch / "web" / "node_modules" / "playwright-core").mkdir(parents=True)
        (scratch / "app" / "node_modules" / "vitest").mkdir(parents=True)
        bin_dir = scratch / "bin"
        bin_dir.mkdir()
        seen = scratch / "npx-env"
        (bin_dir / "npx").write_text(f'#!/bin/sh\nenv > "{seen}"\nexit 1\n')
        (bin_dir / "npx").chmod(0o755)
        sentinel = scratch / "someone-elses.log"
        sentinel.write_text("keep me\n")
        iso = scratch / "shifu-iso.fake"
        (iso / "user").mkdir(parents=True)
        env = dict(os.environ, HOME=str(iso / "user"), SHIFU_HOME=str(iso / "home"), TMUX_TMPDIR="/tmp/shifu-tmux.fake",
                   PATH=f"{bin_dir}:{os.environ['PATH']}", DEBUG="pw:*", DEBUG_FILE=str(sentinel), PWDEBUG="1",
                   npm_config_pwdebug="1", npm_package_config_pwdebug="1")
        r = subprocess.run([str(runner)], capture_output=True, text=True, env=env)
        self.assertNotEqual(r.returncode, 0)
        names = dict(line.split("=", 1) for line in seen.read_text().splitlines() if "=" in line)
        for name in ("DEBUG", "DEBUG_FILE", "npm_config_pwdebug", "npm_package_config_pwdebug"):
            self.assertNotIn(name, names)
        self.assertEqual(names.get("PWDEBUG"), "0")
        self.assertEqual(sentinel.read_text(), "keep me\n")

    def test_it_runs_itself_through_isolated_test_whatever_it_is_given(self):
        # A copy of the runner beside a stand-in isolated-test.sh that only records that it ran, and with what. A HOME
        # that only looks like the isolated one (SHIFU_HOME not beside it), and the old --isolated flag, are not
        # trusted: the runner hands itself to the wrapper. Nothing is written to the HOME given here.
        scratch = Path(tempfile.mkdtemp(prefix="setup-browser-test."))
        self.addCleanup(shutil.rmtree, scratch)
        (scratch / "scripts" / "dev").mkdir(parents=True)
        runner = scratch / "scripts" / "dev" / "browser-tests.sh"
        shutil.copy(DEV / "browser-tests.sh", runner)
        shutil.copy(DEV / "check-links.sh", runner.parent / "check-links.sh")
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
        self.assertEqual(record.read_text().splitlines(), ["--allowlist", str(runner), "--isolated", "--jobs", "3"])
        self.assertEqual(list(fake.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
