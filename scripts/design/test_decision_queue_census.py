"""Tests for decision_queue_census.py: python3 -m unittest scripts/design/test_decision_queue_census.py"""
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(__file__))
import decision_queue_census as census_mod  # noqa: E402

NOW = 1_800_000_000
DAY = 86400


def row(status, kind="claude", waiting_for=None, days=0.5, **extra):
    r = {"name": "x", "kind": kind, "status": status, "since": NOW - days * DAY, "last_message": "SECRET TEXT"}
    if waiting_for is not None:
        r["waiting_for"] = waiting_for
    r.update(extra)
    return r


ROWS = [
    row("needs_approval", waiting_for="Bash：npm publish", days=0.2),
    row("needs_reply", waiting_for="**要我现在合并吗？**", days=2),
    row("needs_reply", waiting_for="Use Postgres or SQLite?", days=8),
    row("needs_reply", waiting_for="Which file should I open?", days=4),
    row("needs_reply", waiting_for="改好了。", kind="codex", days=1.5),
    row("needs_reply", kind="antigravity", days=0.1),
    row("running"),
    row("exited", asleep=True),
]
TEXT = "Task sign-offs\nA (t-1) · awaiting master sign-off · x\nB (t-2) · awaiting master sign-off · y\n"


class Census(unittest.TestCase):
    def test_counts(self):
        c = census_mod.census(ROWS, TEXT, NOW)
        self.assertEqual(c["conversations"], 8)
        self.assertEqual(c["waiting"], 6)
        self.assertEqual(c["waiting_by_agent"], {"claude": 4, "codex": 1, "antigravity": 1})
        self.assertEqual(
            c["waiting_by_kind"],
            {"approval": 1, "reply_question": 3, "reply_finished_turn": 1, "reply_without_detail": 1},
        )
        self.assertEqual(c["question_shape_estimate"], {"yes_no": 1, "names_alternatives": 1, "open": 1})
        self.assertEqual(c["waiting_age_days"]["over_1d"], 4)
        self.assertEqual(c["waiting_age_days"]["oldest"], 8.0)
        self.assertEqual(c["asleep"], 1)
        self.assertEqual(c["tasks_awaiting_master_signoff"], 2)

    def test_signoff_rows_in_both_languages_and_nothing_else(self):
        text = (
            "Task sign-offs\nA (t-1) · awaiting master sign-off · x\nB (t-2) · signed off · y\n"
            "甲 (t-3) · 等待师傅签字 · z\n乙 (t-4) · 已签字 · w\n"
            "  Last said: Nothing awaiting master sign-off · here\n"
        )
        self.assertEqual(census_mod.awaiting_master(text), 2)

    def test_summary_with_its_own_brackets_and_dots(self):
        rows = "Task sign-offs\nA (t-1) · awaiting master sign-off · Verified API (v2) · works · d\n"
        self.assertEqual(census_mod.awaiting_master(rows), 1)
        self.assertEqual(census_mod.awaiting_master("Task sign-offs\nShip (v2) · review · x (t-1) · awaiting master sign-off · y\n"), 1)

    def test_a_row_that_could_be_read_two_ways_is_not_guessed(self):
        read = census_mod.signoffs("Task sign-offs\nShip (draft) · signed off · p1 (t-1) · awaiting master sign-off · y\n")
        self.assertEqual((read["awaiting"], read["ambiguous_rows"]), (0, 1))

    def test_headings_and_diagnostics_are_matched_exactly(self):
        text = (
            "Task sign-offs\nIn the terminal workbench add an action (t-1) · awaiting master sign-off · x\n"
            "could not be listed this time (t-2) · awaiting master sign-off · y\n"
        )
        c = census_mod.census([], text, NOW)
        self.assertEqual(c["tasks_awaiting_master_signoff"], 2)
        self.assertTrue(c["signoff_read"]["app"]["complete"])
        self.assertFalse(census_mod.signoffs("Task sign-offs\n任务 t-2 的签字不可读：坏了\n")["complete"])

    def test_an_unqueried_workbench_is_unknown(self):
        c = census_mod.census([], "", NOW, terminal_queried=False)
        self.assertIsNone(c["terminal_workbench_tasks_awaiting_master_signoff"])

    def test_unreadable_signoffs_are_not_complete(self):
        read = census_mod.signoffs("Task sign-offs\nA (t-1) · awaiting master sign-off · x\nSign-offs unavailable for task t-2: bad\n")
        self.assertEqual((read["awaiting"], read["complete"]), (1, False))
        self.assertFalse(census_mod.signoffs("Sign-offs unavailable: denied\n")["complete"])

    def test_only_rows_under_the_signoff_heading(self):
        text = "Needs reply (1)\n  Waiting on: Note (draft) · awaiting master sign-off · x\n\n任务签字\n甲 (t-3) · 等待师傅签字 · z\n"
        self.assertEqual(census_mod.awaiting_master(text), 1)

    def test_terminal_workbench_signoffs_are_counted_apart(self):
        text = (
            "Task sign-offs\nA (t-1) · awaiting master sign-off · x\n\n"
            "In the terminal workbench (started with shifu new; run shifu to open it):\n"
            "Task sign-offs\nB (t-2) · awaiting master sign-off · y\nC (t-3) · 等待师傅签字 · z\n"
        )
        c = census_mod.census([], text, NOW)
        self.assertEqual(c["tasks_awaiting_master_signoff"], 1)
        self.assertEqual(c["terminal_workbench_tasks_awaiting_master_signoff"], 2)

    def test_median_of_an_even_sample(self):
        rows = [row("needs_reply", days=1), row("needs_reply", days=3)]
        self.assertEqual(census_mod.census(rows, "", NOW)["waiting_age_days"]["median"], 2.0)

    def test_question_rule_matches_the_app(self):
        # src/agent.rs asks_question: trailing markdown and closing brackets do not hide the question mark.
        self.assertTrue(census_mod.is_question("**Merge now?**"))
        self.assertTrue(census_mod.is_question("（可以吗？）"))
        self.assertFalse(census_mod.is_question("Done."))
        self.assertFalse(census_mod.is_question(None))

    def test_output_has_no_conversation_text(self):
        with tempfile.TemporaryDirectory() as d:
            sj, st = os.path.join(d, "s.json"), os.path.join(d, "s.txt")
            with open(sj, "w") as f:
                json.dump(ROWS, f)
            with open(st, "w") as f:
                f.write(TEXT)
            out = io.StringIO()
            with redirect_stdout(out):
                census_mod.main(["--status-json", sj, "--status-text", st, "--now", str(NOW), "--json"])
        printed = out.getvalue()
        for secret in ("SECRET", "Postgres", "npm publish", "合并", "改好了"):
            self.assertNotIn(secret, printed)
        self.assertEqual(json.loads(printed)["waiting"], 6)


if __name__ == "__main__":
    unittest.main()
