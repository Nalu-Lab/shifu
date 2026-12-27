"""Tests for scripts/dev/clippy.sh: it pins an exact Rust release, and CI runs it inside the CLI job. And the desktop
app's Rust (app/src-tauri) is compiled by a job that runs on pull requests, and the browser check runs in parallel
parts behind the one check name the ruleset requires. And scripts/dev/scenes.sh, which runs those scenes in WebKit, and
scripts/dev/pictures.mjs, which makes the pictures of the sidebar in the README and on the website.
Also checks the one-off frontend build in scripts/dev/check-frontend.sh.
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
        # job (the ruleset requires four checks by name).
        job = re.search(r"(?ms)^  cli:\n(.*?)(?=^  \S)", workflow)
        self.assertIsNotNone(job, "no cli job in checks.yml")
        self.assertRegex(job.group(1), r"(?m)^      - run: scripts/dev/clippy\.sh$")
        jobs = re.findall(r"(?m)^  ([a-z][a-z0-9-]*):$", workflow.split("\njobs:\n", 1)[1])
        self.assertEqual(jobs, ["supervision", "cli", "cli-macos", "app", "web", "web-gate"])

    def test_clippy_script_is_executable(self):
        self.assertTrue(os.access(DEV / "clippy.sh", os.X_OK))


class FrontendCheck(unittest.TestCase):
    """A real clean checkout and isolation wrapper. Only the build tools are stand-ins."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.repo = self.root / "clean checkout"
        scripts = self.repo / "scripts"
        (scripts / "dev").mkdir(parents=True)
        for name in ("isolated-test.sh", "check-frontend.sh"):
            shutil.copy(DEV / name, scripts / "dev")
        (self.repo / "app").mkdir()
        (self.repo / "app/package.json").write_text("{}")
        (self.repo / ".gitignore").write_text("target/\nnode_modules/\ndist/\nremote/crypto/pkg/\n")
        (scripts / "build-remote-crypto.sh").write_text("""set -eu
test -z "${SHIFU_ID-}"
test -z "${CARGO_TARGET_DIR-}${CARGO_BUILD_TARGET_DIR-}${CARGO_BUILD_BUILD_DIR-}"
test "$PWD" != "$CHECKOUT"
test "$(target/remote-tools/bin/wasm-bindgen)" = "fixture tool"
echo "$PWD" >> "$TRACE"
mkdir -p remote/crypto/{pkg,target}
touch remote/crypto/pkg/output
""")
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(PATH=str(self.root) + os.pathsep + os.environ["PATH"], CHECKOUT=str(self.repo), SHIFU_ID="live")
        for args in (["init", "-q"], ["add", ".gitignore", "app", "scripts"], ["-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
                      "commit", "-qm", "source"]):
            subprocess.run(["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgSign=false", *args],
                           cwd=self.repo, env=self.env, check=True)
        self.tool = self.root / "wasm tool"
        self.tool.write_text("#!/bin/sh\necho 'fixture tool'\n")
        self.tool.chmod(0o755)
        npm = self.root / "npm"
        npm.write_text("""#!/bin/sh
set -eu
test -f package.json && test -f ../remote/crypto/pkg/output || exit 2
echo "$1" >> "$TRACE"
case "$1" in
  ci) if test "${NODE_ENV-}" = production; then
        case " $* " in *" --include=dev "*) ;; *) exit 18 ;; esac
      fi
      mkdir node_modules ;;
  test) test -d node_modules; exit "$TEST_STATUS" ;;
  run) test "$2" = build; mkdir dist; echo built > dist/index.html ;;
  *) exit 3 ;;
esac
""")
        npm.chmod(0o755)
        self.trace = self.root / "trace"

    def check(self, status=0, explicit=True):
        args = [self.repo / "scripts/dev/check-frontend.sh"]
        if explicit:
            args.append(self.tool.name)  # relative to the caller, with a space
        return subprocess.run(args, cwd=self.root, text=True, capture_output=True,
                              env=dict(self.env, TRACE=str(self.trace), TEST_STATUS=str(status)))

    def test_only_the_default_tool_can_fall_back_to_path(self):
        self.tool.rename(self.root / "wasm-bindgen")
        self.assertEqual(self.check().returncode, 2)
        self.assertFalse(self.trace.exists())
        result = self.check(explicit=False)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_git_environment_from_a_caller_cannot_select_another_checkout(self):
        self.env.update(GIT_DIR=str(self.root / ".git"), GIT_WORK_TREE=str(self.root))
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_success_and_failure_leave_only_the_original_outputs(self):
        other = self.root / "app"
        other.mkdir()
        # A caller can have a different app/ on the shell's directory search path.
        self.env["CDPATH"] = str(self.root)
        self.env["NODE_ENV"] = "production"
        self.env.update(CARGO_TARGET_DIR="outer", CARGO_BUILD_TARGET_DIR="outer", CARGO_BUILD_BUILD_DIR="outer")
        keep = self.repo / "app/node_modules/keep"
        keep.parent.mkdir()
        keep.write_text("original")
        for status in (0, 37):
            result = self.check(status)
            self.assertEqual(result.returncode, status, result.stderr)
            snapshot, *calls = self.trace.read_text().splitlines()
            self.trace.unlink()
            self.assertEqual(calls, ["ci", "test"] if status else ["ci", "test", "run"])
            self.assertFalse(Path(snapshot).exists(), snapshot)
            self.assertEqual(list(other.iterdir()), [])
            self.assertEqual(keep.read_text(), "original")
            for path in ("target", "app/dist", "remote/crypto/target", "remote/crypto/pkg"):
                self.assertFalse((self.repo / path).exists(), path)

    def test_uncommitted_edits_are_never_reported_as_tested(self):
        new = self.repo / "app/new.ts"
        new.write_text("unstaged")
        self.assertNotEqual(self.check().returncode, 0)
        new.unlink()
        (self.repo / "app/package.json").write_text("changed")
        self.assertNotEqual(self.check().returncode, 0)
        subprocess.run(["git", "add", "app/package.json"], cwd=self.repo, env=self.env, check=True)
        self.assertNotEqual(self.check().returncode, 0)
        self.assertFalse(self.trace.exists())


class MainChecksFinish(unittest.TestCase):
    """The next merge does not cancel main's run: its macOS job runs nowhere else (#571)."""

    def test_only_a_pull_request_cancels_its_earlier_run(self):
        workflow = (ROOT / ".github" / "workflows" / "checks.yml").read_text()
        self.assertEqual(re.findall(r"(?m)^ *cancel-in-progress: (.*)$", workflow), ["${{ github.event_name == 'pull_request' }}"])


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
        # Checked as the app, not only as its tests: a test-only helper that production code calls compiles under
        # cfg(test) (#470). --all-targets checks both.
        self.assertRegex(job, r"(?m)^      - run: cargo check --locked --all-targets --manifest-path src-tauri/Cargo\.toml$")
        self.assertRegex(job, r"(?m)^            app/src-tauri$", "the app crate's build is not cached")


class WebRuntimeParts(unittest.TestCase):
    """The desktop scene files run in parallel parts, one runner each (#501), and the check the ruleset requires by name,
    "shifu web runtime (real headless Chromium)", is green only when every part is."""

    def job(self, name):
        workflow = (ROOT / ".github" / "workflows" / "checks.yml").read_text()
        job = re.search(rf"(?ms)^  {name}:\n(.*?)(?=^  \S|\Z)", workflow)
        self.assertIsNotNone(job, f"no {name} job in checks.yml")
        return job.group(1)

    def matrix_parts(self):
        parts = re.search(r"(?m)^        part: \[([\d, ]+)\]$", self.job("web"))
        self.assertIsNotNone(parts, "no `part: [...]` matrix in the web job")
        return [int(p) for p in parts.group(1).split(",")]

    def test_the_scenes_run_in_parts_on_runners_of_their_own(self):
        job = self.job("web")
        self.assertRegex(job, r"(?m)^    strategy:\n      # .*\n      fail-fast: false\n      matrix:\n        part: \[1, 2, 3, 4, 5, 6\]$")
        # Each part asks app/tests/scene-parts.mjs for its files, which fails when the list and the matrix differ.
        self.assertIn('files=$(node tests/scene-parts.mjs "$PART" "$PARTS")', job)
        self.assertIn("npm test -- --no-file-parallelism $files", job)
        self.assertRegex(job, r"(?m)^          PART: \$\{\{ matrix\.part \}\}$")
        self.assertRegex(job, r"(?m)^          PARTS: \$\{\{ strategy\.job-total \}\}$")
        # No part runs the scene files of another.
        self.assertNotRegex(job, r"tests/[a-z-]+\.test\.mjs")

    def test_webs_own_tests_run_in_one_part_only(self):
        job = self.job("web")
        self.assertRegex(job, r"(?m)^    defaults:\n      run:\n        working-directory: web$")
        self.assertRegex(job, r"(?m)^      - if: matrix\.part == 6\n        run: npm test$")
        # The job's only other test command is the scenes', in app/: a second step, or a line in another one, would run
        # web/'s own tests in more parts.
        commands = re.findall(r"(?m)^ *(?=[^ #])(.*(?:\bnpm\b.*\bt(?:st|est)?\b|\bnode\b.*--test\b).*)$", job)
        self.assertEqual(commands, ["run: npm test", "npm test -- --no-file-parallelism $files"])

    def test_each_part_reports_its_own_pass_after_its_tests(self):
        job = self.job("web")
        for part in self.matrix_parts():
            self.assertRegex(job, rf"(?m)^      part{part}: \$\{{\{{ steps\.passed\.outputs\.part{part} \}}\}}$")
        # The last step, so that it runs only when every step before it passed; each part sets only its own output.
        last = re.split(r"(?m)^      - ", job)[-1]
        self.assertEqual(last, 'id: passed\n        run: echo "part$PART=passed" >> "$GITHUB_OUTPUT"\n'
                               "        env:\n          PART: ${{ matrix.part }}\n\n")

    def test_the_required_check_passes_only_when_every_part_did(self):
        job = self.job("web-gate")
        self.assertRegex(job, r"(?m)^    name: shifu web runtime \(real headless Chromium\)$")
        self.assertRegex(job, r"(?m)^    needs: web$")
        # Skipped would count as passed: the gate runs whatever the parts did, and fails unless they all passed.
        self.assertRegex(job, r"(?m)^    if: always\(\) && github\.event_name != 'schedule'$")
        self.assertRegex(job, r"(?m)^          RESULT: \$\{\{ needs\.web\.result \}\}$")

        # The gate's own script, run as GitHub runs it, with its PASSED line filled in as GitHub would from the parts'
        # outputs (an output a part never set is empty).
        script = re.search(r"(?m)^      - run: \|\n((?:          .*\n)+)", job)
        self.assertIsNotNone(script, "no script in the gate")
        script = "".join(line[10:] for line in script.group(1).splitlines(keepends=True))
        template = re.search(r"(?m)^          PASSED: (.*)$", job).group(1)
        parts = self.matrix_parts()
        self.assertEqual(re.findall(r"needs\.web\.outputs\.part(\d+)", template), [str(p) for p in parts])

        def gate(result, outputs):
            passed = re.sub(r"\$\{\{ needs\.web\.outputs\.(part\d+) \}\}", lambda m: outputs.get(m.group(1), ""), template)
            return subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script], capture_output=True,
                                  text=True, env={"PATH": os.environ["PATH"], "RESULT": result, "PASSED": passed})

        every = {f"part{p}": "passed" for p in parts}
        self.assertEqual(gate("success", every).returncode, 0)
        # A part cancelled before it got a runner: the matrix can still read `success`, but its output is missing.
        for p in parts:
            r = gate("success", {k: v for k, v in every.items() if k != f"part{p}"})
            self.assertEqual(r.returncode, 1, f"the gate passed without part {p}'s output")
            self.assertIn("::error::", r.stdout)
            self.assertNotIn(f"{p}=passed", r.stdout)
        self.assertEqual(gate("success", {}).returncode, 1)
        for result in ("failure", "cancelled", "skipped", ""):
            self.assertEqual(gate(result, every).returncode, 1, f"the gate passed on {result!r}")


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


class ScenesInWebKit(unittest.TestCase):
    """scenes.sh in a small copy of the tree, with stand-ins for node and npm that write down how they were called."""

    def scenes(self, *files, webkit=True, listed=True, without=None):
        tmp = Path(tempfile.mkdtemp(prefix="scenes-test.")).resolve()
        self.addCleanup(shutil.rmtree, tmp)
        for d in ("scripts/dev", "app/node_modules/vitest", "web/node_modules/playwright-core", "bin"):
            (tmp / d).mkdir(parents=True)
        if without:
            (tmp / without).rmdir()
        for script in ("scenes.sh", "isolated-test.sh"):
            shutil.copy(DEV / script, tmp / "scripts" / "dev" / script)
        note = 'echo "$(basename "$0")|${PWDEBUG-}${DEBUG_FILE-}|${SHIFU_SOCKET-}|$HOME|${SHIFU_TEST_CONNECTOR-}|$*" >> "$CALLS"'
        (tmp / "bin" / "npm").write_text(f"#!/bin/sh\n{note}\n")
        (tmp / "bin" / "node").write_text(f"""#!/bin/sh
{note}
case "$*" in
  "tests/scene-parts.mjs all") {'echo "tests/a.test.mjs tests/b.test.mjs"' if listed else 'exit 1'};;
  *executablePath*) {'exit 0' if webkit else 'exit 1'};;
  *) exit 9;;
esac
""")
        for tool in ("npm", "node"):
            (tmp / "bin" / tool).chmod(0o755)
        calls = tmp / "calls"
        calls.touch()
        env = {"PATH": f"{tmp}/bin:/usr/bin:/bin", "HOME": str(tmp), "TMPDIR": str(tmp), "CALLS": str(calls), "CDPATH": ".",
               "PWDEBUG": "1", "DEBUG_FILE": str(tmp / "log"), "SHIFU_SOCKET": "live"}
        r = subprocess.run([str(tmp / "scripts" / "dev" / "scenes.sh"), *files], capture_output=True, text=True, env=env)
        called = [line.split("|") for line in calls.read_text().splitlines()]
        return r, tmp, [c for c in called if c[0] == "node"], [c for c in called if c[0] == "npm"]

    def test_it_runs_the_scenes_in_webkit_away_from_the_person(self):
        for files, expected in (((), "tests/a.test.mjs tests/b.test.mjs"), (("tests/b.test.mjs",), "tests/b.test.mjs")):
            r, tmp, node, npm = self.scenes(*files)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(len(npm), 1, npm)
            _, _, socket, home, connector, args = npm[0]
            self.assertEqual(args, f"test -- --no-file-parallelism {expected}")
            self.assertEqual(connector, f"{tmp}/web/test/webkit-connector.cjs")
            # isolated-test.sh's doing: another home, and nothing of the live session.
            self.assertNotEqual(home, str(tmp))
            self.assertEqual(socket, "")
            # What makes Playwright open a window or empty a file reaches nothing that loads it.
            self.assertEqual({c[1] for c in node + npm}, {""})

    def test_when_something_is_missing_it_says_so_and_runs_no_test(self):
        for how, says in ((dict(webkit=False), "npx playwright-core install --no-remove webkit"), (dict(listed=False), ""),
                          (dict(without="app/node_modules/vitest"), "app first"),
                          (dict(without="web/node_modules/playwright-core"), "web first")):
            r, _, _, npm = self.scenes(**how)
            self.assertNotEqual(r.returncode, 0, how)
            self.assertIn(says, r.stderr)
            self.assertEqual(npm, [], how)


NOTE = """import { appendFileSync } from "node:fs";
const note = (line) => appendFileSync(process.env.CALLS, line + "\\n");
"""
FAKE_VITE = NOTE + """export const createServer = async () => (note("server"),
  { listen: async () => {}, resolvedUrls: { local: ["http://127.0.0.1:1/"] }, close: async () => note("server closed") });
"""
FAKE_PLAYWRIGHT = NOTE + """export const webkit = { executablePath: () => process.env.WEBKIT, launch: async ({ headless }) => {
  note(`browser headless=${headless} PWDEBUG=${process.env.PWDEBUG} ${process.env.DEBUG_FILE ?? ""}`);
  return { newPage: async () => { if (!process.env.DRAWS) throw new Error("staged failure"); return page; }, close: async () => note("browser closed") };
} };
const nothing = async () => {}, bounds = { x: 0, y: 0, width: 0, height: 0 };
const part = { getByRole: () => part, first: () => part, click: nothing, boundingBox: async () => bounds, evaluate: async () => 0 };
const page = { ...part, on: () => {}, route: nothing, goto: nothing, waitForFunction: nothing, waitForTimeout: nothing, close: nothing, mouse: { move: nothing },
  evaluate: async () => Buffer.from("new picture").toString("base64"), screenshot: async () => Buffer.from("window") };
"""


class SidebarPictures(unittest.TestCase):
    """pictures.mjs in a small copy of the tree, with stand-ins for Vite, Playwright and cwebp that write down what they
    were asked; and the pictures it made, against the pages that show them."""

    def run_it(self, without=None, platform="darwin", out=None, cwebp='[ "$1" = -version ] || cat'):
        tmp = Path(tempfile.mkdtemp(prefix="pictures-test.")).resolve()
        self.addCleanup(shutil.rmtree, tmp)
        files = {
            "scripts/dev/pictures.mjs": (DEV / "pictures.mjs").read_text(),
            "app/index.html": "",
            "app/node_modules/vite/package.json": '{"type": "module"}',
            "app/node_modules/vite/dist/node/index.js": FAKE_VITE,
            "web/node_modules/playwright-core/index.mjs": FAKE_PLAYWRIGHT,
            "webkit": "",
            "bin/cwebp": f"#!/bin/sh\n{cwebp}\n",
        }
        for name, text in files.items():
            if name != without:
                (tmp / name).parent.mkdir(parents=True, exist_ok=True)
                (tmp / name).write_text(text)
        if without != "bin/cwebp":
            (tmp / "bin" / "cwebp").chmod(0o755)
        if out:
            # PATH is only that folder, and the stand-in for cwebp runs cat.
            (tmp / "bin" / "cat").symlink_to(shutil.which("cat"))
        (tmp / "temporary").mkdir()
        (tmp / "calls").touch()
        env = {"PATH": f"{tmp}/bin", "HOME": str(tmp), "TMPDIR": str(tmp / "temporary"), "CALLS": str(tmp / "calls"),
               "WEBKIT": str(tmp / "webkit"), "PWDEBUG": "1", "npm_config_pwdebug": "1", "DEBUG_FILE": str(tmp / "log"),
               **({"DRAWS": "1"} if out else {})}
        on = f"data:text/javascript,Object.defineProperty(process,'platform',{{value:'{platform}'}})"
        r = subprocess.run([shutil.which("node"), "--import", on, str(tmp / "scripts" / "dev" / "pictures.mjs"),
                            *([str(tmp / "app"), str(out)] if out else [])],
                           capture_output=True, text=True, env=env)
        # It leaves nothing in the temporary folder, and writes no picture when it fails.
        self.assertEqual(os.listdir(tmp / "temporary"), [])
        self.assertFalse((tmp / "docs").exists() or (tmp / "site").exists())
        return r, (tmp / "calls").read_text().splitlines()

    def test_a_failure_ends_the_browser_and_the_server_and_no_window_opens(self):
        r, calls = self.run_it()
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("staged failure", r.stderr)
        # PWDEBUG would open a window all the same; Playwright asks npm's settings where it is not set at all.
        self.assertEqual(calls, ["server", "browser headless=true PWDEBUG=0 ", "browser closed", "server closed"])

    def test_a_link_where_a_picture_goes_is_replaced_and_what_it_leads_to_stays(self):
        for cwebp, made in (('[ "$1" = -version ] || cat', 8), ('[ "$1" = -version ]', 1)):
            out = Path(tempfile.mkdtemp(prefix="pictures-out."))
            self.addCleanup(shutil.rmtree, out)
            own = out / "own"
            own.write_text("the person's own")
            links = [out / "docs/images/shifu-workspace-en.png", out / "site/assets/main-en.webp"]
            for path, link in zip(links, (os.symlink, os.link)):
                path.parent.mkdir(parents=True)
                link(own, path)
            r, _ = self.run_it(out=out, cwebp=cwebp)
            self.assertEqual(r.returncode == 0, made == 8, r.stderr)
            self.assertEqual(own.read_text(), "the person's own")
            new = [p for p in out.rglob("*") if p.is_file() and p.read_text() == "new picture"]
            self.assertEqual(len(new), made, new)
            # A picture that fails leaves the old one there, and nothing beside it.
            self.assertEqual(links[1].read_text(), "new picture" if made == 8 else "the person's own")
            self.assertEqual(list(out.rglob(".*")), [])

    def test_when_something_is_missing_it_says_so_and_starts_nothing(self):
        for how, says in ((dict(platform="linux"), "run it on a Mac"),
                          (dict(without="app/node_modules/vite/dist/node/index.js"), "app first"),
                          (dict(without="web/node_modules/playwright-core/index.mjs"), "web first"),
                          (dict(without="webkit"), "npx playwright-core install --no-remove webkit"),
                          (dict(without="bin/cwebp"), "brew install webp")):
            r, calls = self.run_it(**how)
            self.assertEqual(r.returncode, 2, r.stderr)
            self.assertIn(says, r.stderr)
            self.assertEqual(calls, [], how)

    def test_the_pictures_have_the_sizes_the_script_and_the_pages_say(self):
        def size(path):
            data = path.read_bytes()
            if path.suffix == ".png":
                return int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")
            self.assertEqual(data[12:16], b"VP8L", f"{path.name} is not lossless WebP, as the script writes it")
            bits = int.from_bytes(data[21:25], "little")
            return (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1

        made = re.findall(r'"((?:docs/images|site/assets)/[a-z-]+-\{L\}\.(?:png|webp))": \(.*?\) => \[.*, (\d+), (\d+)\]',
                          (DEV / "pictures.mjs").read_text())
        self.assertEqual(len(made), 4, made)
        for lang, page in (("zh", "site/index.html"), ("en", "site/en/index.html")):
            html = (ROOT / page).read_text()
            for name, width, height in made:
                path = ROOT / name.replace("{L}", lang)
                self.assertEqual(size(path), (int(width), int(height)), path)
                # Where the page shows it, it reserves that room.
                for tag in re.findall(rf'<[^<>]*/{re.escape(path.name)}"[^<>]*>', html):
                    self.assertIn(f' width="{width}" height="{height}"', tag)


if __name__ == "__main__":
    unittest.main()
