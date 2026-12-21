"""Synthetic protocol tests; fake child is not a NODES or LLM measurement."""
import json
from pathlib import Path
import sys
import tempfile
import time
import unittest
from ai_cross_call import Halt, Session


def fake():
    root = Path(sys.argv[3])
    p = json.loads((root / sys.argv[4]).read_text(encoding="utf-8"))
    candidate = p["candidates"][0]
    state = candidate["state"]
    preview = "--evaluate-only" in sys.argv
    if state == "hang":
        time.sleep(10)
    if state == "flood":
        sys.stderr.write("x" * 1000000)
        return 1
    if state == "malformed":
        print("not JSON")
        return 0
    status = "goals_met" if preview else "achieved"
    attempt = {"status": "goals_met", "metrics": {"width_mm": 20},
               "goals": [{"goal": g, "met": True} for g in p["goals"]]}
    artifacts = []
    if state in ("bad", "unmet", "weight"):
        status = "not_achieved"
        attempt = {"status": {"bad": "invalid_plan", "unmet": "goals_unmet",
                              "weight": "weight_limit"}[state]}
    if state == "false_success":
        attempt["goals"][0]["met"] = False
    if not preview and status == "achieved":
        if state == "drift":
            attempt["metrics"]["width_mm"] = 21
        for name in [p["save"]] + [e["file"] for e in p["exports"]]:
            (root / name).write_bytes(b"synthetic")
            artifacts.append({"file": name, "bytes": 9, "reload_verified": True,
                              "output_re_evaluated": True})
        if state == "partial":
            status = "partial"
    if state == "preview_write" and preview:
        (root / p["save"]).write_bytes(b"unexpected")
    ok = status in ("achieved", "goals_met")
    print(json.dumps({"api_version": 1, "command": "workflow", "ok": ok,
                      "result": {"status": status, "attempts": [attempt], "artifacts": artifacts}}))
    return 0 if ok else 1


class Tests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.template = {"version": 1, "candidates": [], "save": "part.morph",
                         "exports": [{"file": "part.stl", "format": "stl"}],
                         "goals": [{"kind": "range", "metric": "width_mm", "min": 20, "max": 20}],
                         "limits": {"iterations": 3, "timeout_ms": 60000,
                                    "max_weight": 1000, "max_output_bytes": 1000}}

    def session(self, name="work", **kwargs):
        return Session([sys.executable, str(Path(__file__).resolve()), "--fake"],
                       self.root / name, self.template, **kwargs)

    def test_recover_publish_repeatable(self):
        hashes = []
        for name in ("first", "second"):
            s = self.session(name)
            for state in ("bad", "unmet", "good"):
                s.evaluate({"state": state})
            self.assertFalse((s.root / "part.morph").exists())
            s.publish()
            self.assertEqual(s.calls, 4)
            self.assertEqual((s.root / "part.stl").read_bytes(), b"synthetic")
            hashes.append(s.report("achieved")["sequence_sha256"])
            with self.assertRaisesRegex(Halt, "terminal"):
                s.publish()
        self.assertEqual(*hashes)

    def test_call_budget_includes_publish(self):
        s = self.session(max_calls=1)
        s.evaluate({"state": "good"})
        with self.assertRaisesRegex(Halt, "call_or_response_budget"):
            s.publish()
        self.assertFalse((s.root / "part.morph").exists())
        self.assertEqual(s.calls, 1)

    def test_deadline(self):
        s = self.session(seconds=0.3)
        with self.assertRaisesRegex(Halt, "deadline"):
            s.evaluate({"state": "hang"})
        self.assertLess(time.monotonic() - s.start, 3)

    def test_cancel(self):
        s = self.session()
        s.cancel.touch()
        with self.assertRaisesRegex(Halt, "cancelled"):
            s.evaluate({"state": "good"})
        self.assertEqual(s.calls, 0)

    def test_flood(self):
        s = self.session(response_bytes=1024)
        with self.assertRaisesRegex(Halt, "response_budget"):
            s.evaluate({"state": "flood"})
        self.assertEqual(s.bytes, 1024)

    def test_malformed_and_false_success(self):
        for state, reason in [("malformed", "JSONDecodeError"), ("false_success", "unmet_or_changed_goals")]:
            s = self.session(state)
            with self.assertRaisesRegex(Halt, reason):
                s.evaluate({"state": state})
            self.assertTrue(s.terminal)

    def test_repeat_and_weight_are_terminal(self):
        s = self.session("repeat")
        s.evaluate({"state": "bad"})
        with self.assertRaisesRegex(Halt, "repeated_candidate"):
            s.evaluate({"state": "bad"})
        s = self.session("weight")
        with self.assertRaisesRegex(Halt, "nonrecoverable"):
            s.evaluate({"state": "weight"})
        self.assertTrue(s.terminal)

    def test_preview_write_and_publish_drift(self):
        for state, reason in [("drift", "preview_publish_mismatch"), ("partial", "publication:partial")]:
            s = self.session(state)
            s.evaluate({"state": state})
            with self.assertRaisesRegex(Halt, reason):
                s.publish()
            self.assertTrue((s.root / "part.morph").exists())  # retain evidence
        s = self.session("preview_write")
        with self.assertRaisesRegex(Halt, "preview_published"):
            s.evaluate({"state": "preview_write"})

    def test_no_publish_without_acceptance(self):
        s = self.session()
        s.evaluate({"state": "bad"})
        with self.assertRaisesRegex(Halt, "no_accepted_candidate"):
            s.publish()
        self.assertEqual(s.calls, 1)


if __name__ == "__main__":
    if "--fake" in sys.argv:
        sys.exit(fake())
    unittest.main()
