"""scripts/dev/smoke_agent_files.py runs at the end of the real-agent smoke test, on the person's own ~/.claude and
~/.codex. It may remove only what that run's agents created for that run; everything else it may at most list, and
files that may hold credentials it never opens."""
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "smoke_agent_files.py"
TOKEN = "smoke-real-Ab12Cd"
SESSION = "c9b665a7-5aef-4107-b80b-9c4b20afeedf"
THREAD = "01a27f40-37aa-7222-9478-dd015c5ec826"
# Removing needs to know when a file was created; Linux does not say, and then nothing is removed.
BIRTH = hasattr(os.stat(__file__), "st_birthtime")


class SmokeAgentFiles(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="shifu-smoke-files-")
        self.root = Path(self.temp.name)
        self.home = self.root / "home"
        self.log = self.root / "log"
        self.shifu = self.root / "shifu-home"
        for d in (self.home, self.log, self.shifu / "agents"):
            d.mkdir(parents=True)
        project = f"/private/tmp/{TOKEN}/project-claude"
        # Present before the run began: never removed, even when they mention the run (the caller's own transcript
        # quotes the token; a shared file gets the run's lines appended).
        self.before = {
            "caller": self.write(".claude/projects/-Users-me-work/caller.jsonl", f"I ran the smoke test in {TOKEN}\n"),
            "history": self.write(".claude/history.jsonl", "{}\n"),
            "index": self.write(".codex/session_index.jsonl", "{}\n"),
            "old snapshot": self.write(f".codex/shell_snapshots/{THREAD}.old.sh", f"cd /private/tmp/{TOKEN}\n"),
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
        self.append(self.before["history"], json.dumps({"project": project}) + "\n")
        self.append(self.before["index"], json.dumps({"id": THREAD, "cwd": f"/private/tmp/{TOKEN}/project-codex"}) + "\n")
        self.append(self.before["old snapshot"], "touched again\n")
        self.append(self.before["auth"], f"{TOKEN}\n")
        self.append(self.before["config"], json.dumps({"projects": {project: {}}}) + "\n")
        slug = f"-private-tmp-{TOKEN}-project-claude"
        self.made = {
            "transcripts": self.write(f".claude/projects/{slug}/{SESSION}.jsonl", f'{{"cwd": "{project}"}}\n'),
            "file history": self.write(f".claude/file-history/{SESSION}/starter.json", "{}\n"),
            "session env": self.write(f".claude/session-env/{SESSION}/starter", ""),
            "rollout": self.write(f".codex/sessions/2026/12/16/rollout-x-{THREAD}.jsonl", f"cwd /private/tmp/{TOKEN}\n"),
            "snapshot": self.write(f".codex/shell_snapshots/{THREAD}.1797.sh", f"export SHIFU_HOME=/private/tmp/{TOKEN}\n"),
            "lock": self.write(f".codex/thread-writer-locks/{THREAD}.lock", ""),
            "capabilities": self.write(f".codex/tui-thread-reference-capabilities/{THREAD}", ""),
        }
        # Created during the run by another conversation, about something else: not the run's.
        self.other = self.write(".codex/shell_snapshots/01a27f37-a070-7011-a05a-997cb03694f0.1.sh", "cd /Users/me\n")
        (self.shifu / "agents/claude-project-claude.json").write_text(json.dumps({"session_id": SESSION}))
        # A Codex that was never prompted has no session id in Shifu: its files are found by their names.
        (self.shifu / "agents/codex-project-codex.json").write_text(json.dumps({"session_id": None}))

    def tearDown(self):
        self.temp.cleanup()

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
            sys.executable, str(SCRIPT), str(self.home), str(self.stamp), TOKEN, str(self.log), str(self.shifu)]
        return subprocess.run(argv, capture_output=True, text=True)

    def listed(self, name):
        return set((self.log / name).read_text().splitlines())

    def test_lists_what_the_run_changed_and_never_opens_credentials(self):
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        touched = self.listed("home-files-touched.txt")
        for key in ("history", "index", "old snapshot", "config"):
            self.assertIn(str(self.before[key]), touched, key)
        for key in ("transcripts", "file history", "rollout", "snapshot", "lock", "capabilities"):
            self.assertIn(str(self.made[key]), touched, key)
        self.assertNotIn(str(self.before["auth"]), touched, "a credential file is never opened")
        self.assertNotIn(str(self.before["caller"]), touched, "another project's transcript is not the run's")
        self.assertNotIn(str(self.before["untouched"]), touched)
        self.assertNotIn(str(self.other), touched)

    def test_removes_only_what_the_run_created(self):
        out = self.run_script()
        self.assertEqual(out.returncode, 0, out.stderr)
        for key, path in self.before.items():
            self.assertTrue(path.exists(), f"{key} must stay")
        self.assertIn(TOKEN, self.before["history"].read_text(), "a shared file is not rewritten")
        self.assertTrue(self.other.exists(), "another conversation's file stays")
        if not BIRTH:
            self.assertEqual(self.listed("home-files-removed.txt"), set())
            for key, path in self.made.items():
                self.assertTrue(path.exists(), f"{key}: nothing is removed without creation times")
            return
        removed = self.listed("home-files-removed.txt")
        for key, path in self.made.items():
            self.assertFalse(path.exists(), f"{key} was made by the run and is removed")
        slug_dir = self.made["transcripts"].parent
        self.assertIn(str(slug_dir), removed, "the run's own project folder goes whole")
        self.assertIn(str(self.made["file history"].parent), removed)
        self.assertTrue((self.home / ".codex/sessions/2026/12/16").is_dir(), "the dated folder holding it stays")
        self.assertTrue((self.home / ".claude/projects").is_dir())

    def test_refuses_wrong_arguments_and_changes_nothing(self):
        out = self.run_script(str(self.home))
        self.assertEqual(out.returncode, 2)
        self.assertEqual(list(self.log.iterdir()), [])
        for path in self.made.values():
            self.assertTrue(path.exists())


class SmokeScriptArguments(unittest.TestCase):
    """The smoke test itself starts real agents; only what it does before that is checked here."""
    SH = Path(__file__).resolve().parent / "smoke-real-agents.sh"

    def test_help_and_a_wrong_argument_start_nothing(self):
        with tempfile.TemporaryDirectory(prefix="shifu-smoke-args-") as logs:
            out = subprocess.run(["sh", str(self.SH), "--help"], capture_output=True, text=True)
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertIn("Usage: scripts/dev/smoke-real-agents.sh", out.stdout)
            out = subprocess.run(["sh", str(self.SH), "--logs", logs, "--bogus"], capture_output=True, text=True)
            self.assertEqual(out.returncode, 2)
            self.assertIn("unknown argument --bogus", out.stderr)
            self.assertEqual(os.listdir(logs), [], "no log folder is made before the arguments are read")


if __name__ == "__main__":
    unittest.main()
