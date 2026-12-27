"""scripts/dev/smoke_agent_files.py runs at the end of the real-agent smoke test, on the person's own ~/.claude and
~/.codex. It may remove only what belongs to that run's own conversations; everything else it may at most list, and
files that may hold credentials it never opens."""
import importlib.util
import json
import shutil
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "smoke_agent_files.py"
TOKEN = "smoke-real-Ab12Cd"
CLAUDE = "c9b665a7-5aef-4107-b80b-9c4b20afeedf"      # the run's Claude conversation, recorded by Shifu
CODEX = "01a27f40-37aa-7222-9478-dd015c5ec826"       # the run's Codex conversation, known from its transcript
UNPROMPTED = "01a27f41-1bea-70e0-a64d-d416096af6bf"  # the run's Codex never prompted: only its shell snapshot says so
OTHER = "01a27f37-a070-7011-a05a-997cb03694f0"       # another conversation, started during the run, quoting the folder
# Removing needs to know when a file was created; Linux does not say, and then nothing is removed.
BIRTH = hasattr(os.stat(__file__), "st_birthtime")


def slug(path):
    return "".join(c if c.isalnum() else "-" for c in str(path))


class SmokeAgentFiles(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="shifu-smoke-files-")
        self.root = Path(self.temp.name)
        self.home = self.root / "home"
        self.log = self.root / "log"
        self.run_folder = self.root / TOKEN
        self.shifu = self.run_folder / "home"
        for d in (self.home, self.log, self.shifu / "agents"):
            d.mkdir(parents=True)
        claude_project = self.run_folder / "project-claude"
        claude_project.mkdir()
        # Present before the run began: never removed, even when they mention the run (the caller's own transcript
        # quotes the folder; a shared file gets the run's lines appended).
        self.before = {
            "caller": self.write(".claude/projects/-Users-me-work/caller.jsonl", f"I ran the smoke test in {TOKEN}\n"),
            "history": self.write(".claude/history.jsonl", "{}\n"),
            "index": self.write(".codex/session_index.jsonl", "{}\n"),
            "old snapshot": self.write(f".codex/shell_snapshots/{CODEX}.old.sh", "cd /\n"),
            "auth": self.write(".codex/auth.json", '{"tokens": "secret"}\n'),
            "untouched": self.write(".codex/sessions/2026/12/15/rollout-other.jsonl", "nothing of the run\n"),
            "config": self.write_abs(self.home / ".claude.json", "{}\n"),
        }
        time.sleep(1.2)
        self.stamp = self.root / "stamp"
        self.stamp.write_text("")
        time.sleep(1.2)
        # Written during the run.
        self.append(self.before["caller"], f"{TOKEN}\n")
        self.append(self.before["history"], json.dumps({"project": str(claude_project)}) + "\n")
        self.append(self.before["index"], json.dumps({"id": CODEX}) + "\n")
        self.append(self.before["old snapshot"], f"cd {self.run_folder}\n")
        self.append(self.before["auth"], f"{TOKEN}\n")
        self.append(self.before["config"], json.dumps({"projects": {str(claude_project): {}}}) + "\n")
        meta = lambda thread, cwd: json.dumps({"type": "session_meta", "payload": {"id": thread, "cwd": str(cwd)}}) + "\n"
        self.made = {
            "transcripts": self.write(f".claude/projects/{slug(claude_project)}/{CLAUDE}.jsonl", f'{{"cwd": "{claude_project}"}}\n'),
            "memory": self.mkdir(f".claude/projects/{slug(claude_project)}/memory"),
            "file history": self.write(f".claude/file-history/{CLAUDE}/starter.json", "{}\n"),
            "session env": self.write(f".claude/session-env/{CLAUDE}/starter", ""),
            "rollout": self.write(f".codex/sessions/2026/12/16/rollout-2026-12-16T06-31-33-{CODEX}.jsonl",
                                  meta(CODEX, self.run_folder / "project-codex")),
            "snapshot": self.write(f".codex/shell_snapshots/{CODEX}.1797.sh", "cd /\n"),
            "lock": self.write(f".codex/thread-writer-locks/{CODEX}.lock", ""),
            "capabilities": self.write(f".codex/tui-thread-reference-capabilities/{CODEX}", ""),
            "unprompted snapshot": self.write(f".codex/shell_snapshots/{UNPROMPTED}.1798.sh",
                                              f"export SHIFU_HOME={self.shifu}\nexport PATH=/bin\n"),
            "unprompted lock": self.write(f".codex/thread-writer-locks/{UNPROMPTED}.lock", ""),
        }
        # Created during the run by another conversation that quotes the run folder: not the run's.
        self.other = {
            "rollout": self.write(f".codex/sessions/2026/12/16/rollout-2026-12-16T06-31-40-{OTHER}.jsonl",
                                  meta(OTHER, "/Users/me/work") + f'{{"text": "look at {self.run_folder}/home"}}\n'),
            "snapshot": self.write(f".codex/shell_snapshots/{OTHER}.1.sh", f"# SHIFU_HOME={self.shifu} is not exported\n"),
            "lock": self.write(f".codex/thread-writer-locks/{OTHER}.lock", ""),
        }
        (self.shifu / "agents/claude-project-claude.json").write_text(json.dumps({"session_id": CLAUDE}))
        (self.shifu / "agents/codex-project-codex.json").write_text(json.dumps({"session_id": CODEX}))
        (self.shifu / "agents/codex-unprompted.json").write_text(json.dumps({"session_id": None}))

    def tearDown(self):
        for dirpath, dirnames, _ in os.walk(self.root):
            for d in dirnames:
                os.chmod(os.path.join(dirpath, d), 0o700)
        self.temp.cleanup()

    def mkdir(self, rel):
        path = self.home / rel
        path.mkdir(parents=True)
        return path

    def write(self, rel, text):
        return self.write_abs(self.home / rel, text)

    def write_abs(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        return path

    def append(self, path, text):
        with open(path, "a") as f:
            f.write(text)

    def run_script(self, *args):
        argv = [sys.executable, str(SCRIPT), *args] if args else [
            sys.executable, str(SCRIPT), str(self.home), str(self.stamp), str(self.run_folder), str(self.log)]
        return subprocess.run(argv, capture_output=True, text=True, timeout=60)

    def listed(self, name):
        return set((self.log / name).read_text().splitlines())

    def test_lists_what_the_run_changed_and_never_opens_credentials(self):
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        touched = self.listed("home-files-touched.txt")
        for key in ("history", "index", "old snapshot", "config"):
            self.assertIn(str(self.before[key]), touched, key)
        for key in ("transcripts", "file history", "rollout", "snapshot", "lock", "capabilities", "unprompted snapshot"):
            self.assertIn(str(self.made[key]), touched, key)
        self.assertNotIn(str(self.before["auth"]), touched, "a credential file is never opened")
        self.assertNotIn(str(self.before["caller"]), touched, "another project's transcript is not the run's")
        self.assertNotIn(str(self.before["untouched"]), touched)
        mentioning = self.listed("home-files-mentioning-run.txt")
        for key, path in self.other.items():
            self.assertNotIn(str(path), touched, f"another conversation's {key} is not named in the summary")
        self.assertIn(str(self.other["rollout"]), mentioning, "it is kept in the local log")

    def test_removes_only_the_run_s_own_conversations(self):
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        for key, path in self.before.items():
            self.assertTrue(path.exists(), f"{key} must stay")
        self.assertIn(str(self.run_folder), self.before["history"].read_text(), "a shared file is not rewritten")
        for key, path in self.other.items():
            self.assertTrue(path.exists(), f"another conversation's {key} stays, though it quotes the run folder")
        if not BIRTH:
            self.assertEqual(self.listed("home-files-removed.txt"), set())
            for key, path in self.made.items():
                self.assertTrue(path.exists(), f"{key}: nothing is removed without creation times")
            return
        removed = self.listed("home-files-removed.txt")
        for key, path in self.made.items():
            self.assertFalse(path.exists(), f"{key} belongs to the run and is removed")
        self.assertIn(str(self.made["transcripts"].parent), removed, "the run's own project folder goes whole")
        self.assertIn(str(self.made["file history"].parent), removed)
        self.assertTrue((self.home / ".codex/sessions/2026/12/16").is_dir(), "the dated folder holding it stays")
        self.assertTrue((self.home / ".claude/projects").is_dir())

    def test_a_transcript_that_ran_elsewhere_outweighs_its_snapshot(self):
        # The other conversation's shell snapshot even exports this run's SHIFU_HOME; its transcript says it ran in
        # /Users/me/work, so nothing of it is the run's.
        self.other["snapshot"].write_text(f"export SHIFU_HOME={self.shifu}\n")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        for key, path in self.other.items():
            self.assertTrue(path.exists(), key)

    def test_records_linked_in_from_another_shifu_home_count_for_nothing(self):
        # Another Shifu home whose record names a conversation that ran elsewhere, linked in as the run's records.
        other_home = self.root / "other-shifu"
        (other_home / "agents").mkdir(parents=True)
        stranger = "5e1f0000-0000-4000-8000-000000000002"  # someone's Claude conversation of today
        (other_home / "agents/x.json").write_text(json.dumps({"session_id": OTHER}))
        (other_home / "agents/y.json").write_text(json.dumps({"session_id": stranger}))
        theirs = self.write(f".claude/session-env/{stranger}/starter", "")
        shutil.rmtree(self.shifu / "agents")
        os.symlink(other_home / "agents", self.shifu / "agents")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertTrue(theirs.exists())
        for key, path in self.other.items():
            self.assertTrue(path.exists(), key)

    def test_a_record_naming_a_codex_that_ran_elsewhere_is_not_believed(self):
        (self.shifu / "agents/stray.json").write_text(json.dumps({"session_id": OTHER}))
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        for key, path in self.other.items():
            self.assertTrue(path.exists(), key)

    def test_one_transcript_elsewhere_keeps_every_transcript_of_that_thread(self):
        # The run's own Codex thread also has a transcript saying it ran outside the run folder (written before or
        # after the run's own, in whichever order the folders are walked).
        for stamp in ("06-00-00", "23-59-59"):
            elsewhere = self.write(f".codex/sessions/2026/12/16/rollout-2026-12-16T{stamp}-{CODEX}.jsonl",
                                   json.dumps({"type": "session_meta", "payload": {"id": CODEX, "cwd": "/Users/me/work"}}) + "\n")
            out = self.run_script()
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertTrue(elsewhere.exists())
            self.assertTrue(self.made["rollout"].exists(), "nothing of a thread in doubt is removed")
            elsewhere.unlink()

    def test_an_old_transcript_elsewhere_still_counts(self):
        # A record names a thread whose only transcript is from before the run and says it ran elsewhere; the thread
        # wrote a lock during the run.
        old_thread = "01a27e00-0000-7000-8000-000000000003"
        (self.shifu / "agents/stray.json").write_text(json.dumps({"session_id": old_thread}))
        rollout = self.write(f".codex/sessions/2026/12/15/rollout-2026-12-15T10-00-00-{old_thread}.jsonl",
                             json.dumps({"type": "session_meta", "payload": {"id": old_thread, "cwd": "/Users/me/work"}}) + "\n")
        os.utime(rollout, (1, 1))
        lock = self.write(f".codex/thread-writer-locks/{old_thread}.lock", "")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertTrue(lock.exists())
        self.assertTrue(rollout.exists())

    def test_running_in_a_run_folder_does_not_make_a_codex_the_run_s(self):
        # Someone looking into a running test starts a Codex in one of its project folders: Shifu has no record of it
        # and its shell never had the run's SHIFU_HOME.
        visitor = "01a27fff-0000-7000-8000-000000000001"
        rollout = self.write(f".codex/sessions/2026/12/16/rollout-2026-12-16T06-40-00-{visitor}.jsonl",
                             json.dumps({"type": "session_meta", "payload": {"id": visitor,
                                         "cwd": str(self.run_folder / "project-control")}}) + "\n")
        snapshot = self.write(f".codex/shell_snapshots/{visitor}.1799.sh", f"cd {self.run_folder}/project-control\n")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertTrue(rollout.exists())
        self.assertTrue(snapshot.exists())
        self.assertNotIn(str(rollout), self.listed("home-files-touched.txt"))

    @unittest.skipUnless(BIRTH, "removal needs creation times")
    def test_without_codex_the_claude_files_still_go(self):
        # A Claude-only run (--only 5) on a machine where ~/.codex is missing.
        shutil.rmtree(self.home / ".codex")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertFalse(self.made["transcripts"].exists())
        self.assertFalse(self.made["session env"].exists())

    @unittest.skipUnless(BIRTH, "removal needs creation times")
    def test_a_project_folder_that_cannot_be_removed_is_reported(self):
        projects = self.home / ".claude/projects"
        os.chmod(projects, 0o500)
        try:
            out = self.run_script()
        finally:
            os.chmod(projects, 0o700)
        self.assertEqual(out.returncode, 1, out.stderr)
        self.assertIn(str(self.made["transcripts"].parent), {l.split(" (")[0] for l in self.listed("home-files-not-removed.txt")})

    def test_only_the_agents_own_names_and_never_through_a_link(self):
        elsewhere = self.root / "elsewhere"
        elsewhere.mkdir()
        notes = elsewhere / f"{CLAUDE}.txt"
        notes.write_text("the person's own notes")
        os.symlink(elsewhere, self.home / ".claude/debug")
        named = self.write(f".claude/todos/notes-{CLAUDE}.md", "a file that only contains the id in its name")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertTrue(notes.exists(), "nothing is removed through a linked folder")
        self.assertTrue(named.exists(), "only the exact name the agent gives a conversation's file")

    def test_claude_folders_by_exact_name_and_only_the_run_s_transcripts(self):
        # Another folder whose dashed name starts like the run's, and a file in the run's project folder that is not
        # one of its conversations' transcripts.
        twin = self.write(f".claude/projects/{slug(self.root / (TOKEN + '-copy') / 'project-claude')}/x.jsonl", f"{TOKEN}\n")
        stranger = self.write(f".claude/projects/{slug(self.run_folder / 'project-claude')}/someone-else.jsonl", "{}\n")
        memory = self.made["memory"]
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertTrue(twin.exists(), "a folder that only starts like the run's is not the run's")
        self.assertTrue(stranger.exists(), "a transcript of no conversation of the run stays")
        self.assertNotIn(str(stranger), self.listed("home-files-touched.txt"), "nor is it named in the summary")
        if BIRTH:
            self.assertFalse(memory.exists(), "the empty memory folder Claude made during the run goes")
        if BIRTH:
            self.assertFalse(self.made["transcripts"].exists(), "the run's own transcript goes")
            self.assertNotIn(str(stranger.parent), self.listed("home-files-removed.txt"))

    def test_a_linked_agent_folder_is_not_read(self):
        elsewhere = self.root / "elsewhere-codex"
        (self.home / ".codex").rename(elsewhere)
        os.symlink(elsewhere, self.home / ".codex")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        listed = self.listed("home-files-touched.txt") | self.listed("home-files-mentioning-run.txt")
        self.assertFalse(any("/.codex/" in p for p in listed), listed)
        self.assertTrue((elsewhere / f"thread-writer-locks/{CODEX}.lock").exists())

    def test_a_file_replaced_after_the_check_is_left_alone(self):
        spec = importlib.util.spec_from_file_location("smoke_agent_files", SCRIPT)
        files = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(files)
        checked = self.made["rollout"]
        entry = files.identity(str(checked))
        checked.unlink()
        checked.mkdir()  # someone else's folder now has that name
        (checked / "theirs.txt").write_text("keep")
        removed, failed = files.remove([entry])
        self.assertEqual(removed, [])
        self.assertTrue((checked / "theirs.txt").exists())
        self.assertTrue(failed and "changed after it was checked" in failed[0])

    def test_a_fifo_does_not_stop_it(self):
        os.mkfifo(self.home / ".codex/new.fifo")
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)

    @unittest.skipUnless(BIRTH, "nothing is removed without creation times")
    def test_what_could_not_be_removed_is_reported_and_fails(self):
        own = self.made["file history"].parent
        stuck = own / "sub"
        stuck.mkdir()
        (stuck / "kept.json").write_text("x")
        os.chmod(stuck, 0o500)
        out = self.run_script()
        self.assertEqual(out.returncode, 1, out.stderr)
        self.assertNotIn(str(own), self.listed("home-files-removed.txt"))
        self.assertTrue(any(line.startswith(str(own)) for line in self.listed("home-files-not-removed.txt")))

    def test_refuses_wrong_arguments_and_changes_nothing(self):
        out = self.run_script(str(self.home))
        self.assertEqual(out.returncode, 2)
        self.assertEqual(list(self.log.iterdir()), [])
        for path in self.made.values():
            self.assertTrue(path.exists())


def smoke_helper():
    root = HERE.parents[1]
    example = Path("debug/examples/smoke_helper")
    target = os.environ.get("CARGO_TARGET_DIR") or os.environ.get("CARGO_BUILD_TARGET_DIR")
    if target:
        return Path(target) / example
    local = root / "target" / example
    if not (root / ".git").exists():
        return local
    # Isolated checks and ordinary cargo builds can both have produced a helper in this checkout.
    managed = subprocess.check_output([sys.executable, str(HERE.parent / "build-cache.py"), "path", "--kind", "cli"],
                                      cwd=root, text=True, timeout=30).strip()
    return max((p for p in (Path(managed) / example, local) if p.is_file()),
               key=lambda p: p.stat().st_mtime_ns, default=local)


HELPER = smoke_helper()


@unittest.skipUnless(HELPER.exists(), "the helper is built by cargo build --example smoke_helper (and by cargo test)")
class SmokeHelperRefusesThePersonsShifu(unittest.TestCase):
    def test_a_link_to_the_person_s_shifu_home_is_refused(self):
        with tempfile.TemporaryDirectory(prefix="shifu-smoke-helper-") as temp:
            root = Path(temp)
            user = root / "user"
            live = user / ".shifu/app"
            live.mkdir(parents=True)
            (root / "link").symlink_to(live)
            project, folder = root / "p", root / "f"
            project.mkdir(); folder.mkdir()
            base = {k: v for k, v in os.environ.items() if not k.startswith("SHIFU_")}
            base.update(HOME=str(user), TMUX_TMPDIR=str(root), SHIFU_SOCKET="shifu-app-test")
            for home, socket in ((root / "link", "shifu-app-test"), (live, "shifu-app-test"), (root, "shifu-app")):
                env = dict(base, SHIFU_HOME=str(home), SHIFU_SOCKET=socket)
                out = subprocess.run([str(HELPER), "grant", str(project), str(folder)], env=env,
                                     capture_output=True, text=True, timeout=30)
                self.assertEqual(out.returncode, 2, (home, socket, out.stderr))
            self.assertEqual(list(live.iterdir()), [], "nothing was written into the person's Shifu home")

    def test_a_desktop_home_linked_out_of_shifu_is_refused(self):
        with tempfile.TemporaryDirectory(prefix="shifu-smoke-helper-") as temp:
            root = Path(temp)
            user, desk = root / "user", root / "desk"
            (user / ".shifu").mkdir(parents=True)
            desk.mkdir()
            (user / ".shifu/app").symlink_to(desk)
            project, folder = root / "p", root / "f"
            project.mkdir(); folder.mkdir()
            env = {k: v for k, v in os.environ.items() if not k.startswith("SHIFU_")}
            env.update(HOME=str(user), TMUX_TMPDIR=str(root), SHIFU_SOCKET="shifu-app-test", SHIFU_HOME=str(desk))
            out = subprocess.run([str(HELPER), "grant", str(project), str(folder)], env=env,
                                 capture_output=True, text=True, timeout=30)
            self.assertEqual(out.returncode, 2, out.stderr)
            self.assertEqual(list(desk.iterdir()), [])
            del env["HOME"]
            out = subprocess.run([str(HELPER), "grant", str(project), str(folder)], env=env,
                                 capture_output=True, text=True, timeout=30)
            self.assertEqual(out.returncode, 2, "without HOME it cannot tell, so it refuses")
            self.assertEqual(list(desk.iterdir()), [])


class SmokeScriptArguments(unittest.TestCase):
    """The smoke test itself starts real agents; only what it does before that is checked here."""
    SH = HERE / "smoke-real-agents.sh"

    def run_sh(self, *args, env=None):
        return subprocess.run(["sh", str(self.SH), *args], capture_output=True, text=True, env=env, timeout=60)

    def test_help_and_wrong_arguments_start_nothing(self):
        with tempfile.TemporaryDirectory(prefix="shifu-smoke-args-") as logs:
            out = self.run_sh("--help")
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertIn("Usage: scripts/dev/smoke-real-agents.sh", out.stdout)
            for args, why in ((["--bogus"], "unknown argument --bogus"), (["--only", "9"], "--only takes"),
                              (["--only", "1,,3"], "--only takes"), (["--only", ""], "--only takes")):
                out = self.run_sh("--logs", logs, *args)
                self.assertEqual(out.returncode, 2, args)
                self.assertIn(why, out.stderr, args)
            self.assertEqual(os.listdir(logs), [], "no log folder is made before the arguments are read")

    def test_custom_agent_folders_are_refused(self):
        for name in ("CODEX_HOME", "CLAUDE_CONFIG_DIR"):
            with tempfile.TemporaryDirectory(prefix="shifu-smoke-args-") as logs:
                out = self.run_sh("--logs", logs, env={**os.environ, name: "/elsewhere"})
                self.assertEqual(out.returncode, 2, name)
                self.assertIn(name, out.stderr)
                self.assertEqual(os.listdir(logs), [])


if __name__ == "__main__":
    unittest.main()
