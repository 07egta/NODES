"""Fast contract tests; synthetic values are never published as NODES measurements."""
import argparse
import json
import tempfile
import unittest
from pathlib import Path

import perf_suite as suite


def record(values, peak=100 * 1024 * 1024, fixture=None):
    return {"case": "engine_cold", "scale": 0, "fixture": fixture or {"nodes": 100},
            "warmups": 2, "samples_ms": values, "peak_rss_bytes": peak,
            "memory_method": "test only" if peak is not None else None}


class Contracts(unittest.TestCase):
    def test_nearest_rank_and_small_tail(self):
        summary = suite.percentiles(list(range(1, 101)))
        self.assertEqual([summary[f"p{x}"] for x in (50, 95, 99)], [50, 95, 99])
        self.assertEqual(suite.percentiles([3, 1, 2])["p99"], 3)
        self.assertTrue(suite.percentiles([3, 1, 2])["p99_is_max"])
        for bad in ([], [0], [float("nan")], [float("inf")], [-1]):
            with self.assertRaises(ValueError):
                suite.percentiles(bad)

    def test_regression_requires_repeat_evidence(self):
        base = suite.aggregate([record([1] * 7) for _ in range(4)])
        worse = suite.aggregate([record([1.4] * 7) for _ in range(4)])
        self.assertEqual(suite.compare(base, worse)["status"], "REGRESSION")
        mixed = suite.aggregate([record([x] * 7) for x in (1.9, 1.9, 1, 1)])
        self.assertFalse(suite.compare(base, mixed)["median_regression"])
        same = suite.aggregate([record([1] * 7) for _ in range(4)])
        self.assertEqual(suite.compare(base, same)["status"], "NO_REGRESSION_DETECTED")
        faster = suite.aggregate([record([0.09] * 7) for _ in range(4)])
        self.assertTrue(suite.compare(base, faster)["ten_x_vs_selected_base"])

    def test_memory_unknown_or_regression(self):
        base = suite.aggregate([record([1] * 7) for _ in range(4)])
        unknown = suite.aggregate([record([1] * 7, None) for _ in range(4)])
        self.assertIsNone(suite.compare(base, unknown)["peak_memory_ratio"])
        self.assertEqual(suite.compare(base, unknown)["status"], "WARN")
        high = suite.aggregate([record([1] * 7, 140 * 1024 * 1024) for _ in range(4)])
        self.assertTrue(suite.compare(base, high)["memory_regression"])

    def test_different_fixture_or_protocol_is_rejected(self):
        with self.assertRaises(ValueError):
            suite.aggregate([record([1]), record([1], fixture={"nodes": 200})])
        base = suite.aggregate([record([1] * 7) for _ in range(4)])
        other = suite.aggregate([record([1] * 7, fixture={"nodes": 200}) for _ in range(4)])
        with self.assertRaises(ValueError):
            suite.compare(base, other)
        with self.assertRaises(ValueError):
            suite.compare(base, suite.aggregate([record([1])]))

    def test_report_failed_case_and_unknown_memory(self):
        report = {"baseline_sha": "a", "candidate_sha": "b", "fixture_sha256": "c",
                  "status": "FAILED", "cases": [
                      {"case": "boolean", "scale": 1, "status": "FAILED"},
                      {"case": "mesh_area", "scale": 0, "status": "MEASURED",
                       "candidate": suite.aggregate([record([1], None)])}]}
        md = suite.markdown(report)
        self.assertIn("boolean / medium", md)
        self.assertIn("UNMEASURED", md)
        self.assertIn("Rhino/Grasshopper: UNVERIFIED", md)

    def test_ui_does_not_confuse_cpu_and_display(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            profile = root / "profile.json"
            profile.write_text(json.dumps({"schema": 1, "app_update": {"p95_ms": 1.0}}))
            csv = root / "present.csv"
            csv.write_text("Application,SwapChainAddress,MsBetweenDisplayChange\n"
                           + "NODES3D.exe,0x1,15\n" * 100)
            args = argparse.Namespace(profiles=[profile], presentmon=None, application="NODES3D.exe",
                                      swapchain=None, revision="synthetic-test",
                                      fixture="synthetic-test", protocol="unit test",
                                      power=None, gpu=None, output=root / "cpu.json")
            suite.ui_report(args)
            self.assertIsNone(json.loads(args.output.read_text())["display_frames"])
            args.presentmon = csv
            args.output = root / "display.json"
            suite.ui_report(args)
            report = json.loads(args.output.read_text())
            self.assertTrue(report["display_frames"]["target_60fps"])
            self.assertAlmostEqual(report["display_frames"]["display_interval_equivalent_fps"],
                                   1000 / 15)
            csv.write_text(csv.read_text() + "NODES3D.exe,0x2,15\n")
            args.output = root / "multiple.json"
            with self.assertRaises(ValueError):
                suite.ui_report(args)
            self.assertFalse(args.output.exists())


if __name__ == "__main__":
    unittest.main()
