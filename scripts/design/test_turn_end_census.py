import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import turn_end_census as census


def record(uuid, **more):
    return {"uuid": uuid, "timestamp": "2026-12-20T00:00:00", **more}


def said(text):
    return {"type": "user", "message": {"content": [{"type": "text", "text": text}]}}


class TurnEndCensus(unittest.TestCase):
    def ends(self, *records, extra=""):
        with tempfile.TemporaryDirectory() as home:
            path = Path(home) / "s.jsonl"
            path.write_text("".join(json.dumps(r) + "\n" for r in records) + extra)
            return census.turn_ends(str(path), "2026-12-01")

    def test_errors_count_by_known_type_and_never_print_their_text(self):
        failed = {"type": "assistant", "isApiErrorMessage": True}
        self.assertEqual(
            self.ends(record("1", **failed, error="rate_limit"),
                      record("2", **failed, error="cannot read /secret/path"),
                      record("3", **failed), record("4", **failed, error="rate_limit", isSidechain=True),
                      record("5", type="assistant", isApiErrorMessage=False), extra="not json, isApiErrorMessage\n"),
            {"1": "API error: rate_limit", "2": "API error: other", "3": "API error: other"})

    def test_only_the_whole_marker_is_an_interruption(self):
        marker = "[Request interrupted by user]"
        self.assertEqual(
            self.ends(record("1", **said(marker)),
                      record("2", **said("[Request interrupted by user for tool use]\n")),
                      record("3", **said(f"{marker} what does this mean?")), record("4", **said(f"what is {marker}")),
                      {**record("5", **said(marker)), "timestamp": "2026-11-01T00:00:00"}),
            {"1": "interrupted by the person", "2": "interrupted by the person"})


if __name__ == "__main__":
    unittest.main()
