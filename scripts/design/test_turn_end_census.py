import json
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import turn_end_census as census


class TurnEndCensus(unittest.TestCase):
    def test_the_lead_is_the_first_in_the_stored_order_that_is_on_record(self):
        file = {"tasks": [{"id": "t", "agents": ["a", "b", "c"]}, {"id": "u", "agents": ["d", "gone"]}],
                "agent_order": {"t": ["gone", "b", "a"]}}
        self.assertEqual(census.roles(file, {"a", "b", "c", "d"}),
                         {"a": "not the lead", "b": "lead", "c": "not the lead", "d": "alone in its task"})

    def test_only_waiting_rows_count(self):
        rows = [{"name": "a", "wait_kind": "turn_done"}, {"name": "b", "wait_kind": "none"},
                {"name": "x", "wait_kind": "approval"}]
        self.assertEqual(census.waits(rows, {"tasks": [{"id": "t", "agents": ["a", "b"]}]}),
                         Counter({("lead", "turn_done"): 1, ("in no task", "approval"): 1}))

    def test_reports_on_counts_finished_turns_of_non_leads_unless_the_task_is_quiet(self):
        rows = [{"name": n, "wait_kind": k} for n, k in
                [("a", "turn_done"), ("b", "turn_done"), ("c", "approval"), ("d", "turn_done"), ("e", "turn_done")]]
        file = {"tasks": [{"id": "t", "agents": ["a", "b", "c"]},
                          {"id": "u", "agents": ["d", "e"], "quiet_reports": True}]}
        self.assertEqual(census.reports_on(rows, file), 1)

    def test_turn_ends_skip_sub_agents_old_records_and_quoted_text(self):
        def record(uuid, **more):
            return {"uuid": uuid, "timestamp": "2026-12-20T00:00:00", **more}
        note = {"content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]}
        records = [
            record("1", type="assistant", isApiErrorMessage=True, error="rate_limit"),
            record("2", type="assistant", isApiErrorMessage=True, error="rate_limit", isSidechain=True),
            record("3", type="user", message=note),
            record("4", type="user", message={"content": "what does [Request interrupted by user mean?"}),
            {**record("5", type="user", message=note), "timestamp": "2026-11-01T00:00:00"},
            record("6", type="assistant", isApiErrorMessage=False),
        ]
        with tempfile.TemporaryDirectory() as home:
            path = Path(home) / "s.jsonl"
            path.write_text("".join(json.dumps(r) + "\n" for r in records) + "not json, isApiErrorMessage\n")
            self.assertEqual(census.turn_ends(str(path), "2026-12-01"),
                             {"1": "API error: rate_limit", "3": "interrupted by the person"})


if __name__ == "__main__":
    unittest.main()
