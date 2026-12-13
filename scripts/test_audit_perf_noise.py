#!/usr/bin/env python3
"""Synthetic contract fixtures only; no NODES performance measurement."""
import copy
import tempfile
import unittest
from pathlib import Path

import audit_perf_noise as noise
import compare_engine_perf as engine


def block(i, a=None, b=None):
    return {
        "schema": "nodes-aa-v1", "base_sha": "a" * 40, "candidate_sha": "a" * 40,
        "fixture_sha256": "b" * 64, "raw_sha256": f"{i:064x}",
        "run_id": f"synthetic-{i}", "source": f"synthetic-source-{i}",
        "protocol": "synthetic-only", "environment": {k: "synthetic" for k in noise.ENV_KEYS},
        "warmups_per_side": 1, "order": ["AB", "BA", "AB", "BA", "AB", "BA", "AB"],
        "metrics": {"eval": {"domain": "evaluation", "unit": "ms",
                            "absolute_floor": 0.5, "relative_floor": 0.25,
                            "a": [10] * 7 if a is None else a,
                            "b": [10] * 7 if b is None else b}},
    }


class NoiseTests(unittest.TestCase):
    def test_no_hit_never_pass(self):
        report = noise.audit([block(i) for i in range(3)])
        self.assertEqual(report["status"], "DESCRIPTIVE_ONLY")
        self.assertEqual(report["metrics"]["eval"]["interpretation"],
                         "NO_HIT_OBSERVED_NOT_A_PASS")
        self.assertEqual(report["unmeasured_domains"],
                         ["startup", "geometry", "memory", "ui_response"])

    def test_bidirectional_and_outlier(self):
        report = noise.audit([block(0, b=[13] * 7),
                              block(1, a=[13] * 7),
                              block(2, b=[10] * 6 + [100])])
        m = report["metrics"]["eval"]
        self.assertEqual(m["blocks_with_threshold_hit"], 2)
        self.assertTrue(m["blocks"][0]["a_to_b"]["would_flag"])
        self.assertTrue(m["blocks"][1]["b_to_a"]["would_flag"])
        self.assertFalse(m["blocks"][2]["a_to_b"]["would_flag"])
        self.assertEqual(m["max_absolute_pair_delta"], 90)
        self.assertEqual(m["max_absolute_block_median_gap"], 3)

    def test_absolute_floor_and_zero(self):
        report = noise.audit([block(i, a=[0] * 7, b=[0.1] * 7) for i in range(3)])
        self.assertEqual(report["metrics"]["eval"]["blocks_with_threshold_hit"], 0)

    def test_reject_incomparable_or_missing(self):
        for key, value in [
            ("candidate_sha", "c" * 40), ("fixture_sha256", "c" * 64),
            ("protocol", "different"), ("raw_sha256", f"{0:064x}"),
            ("run_id", "synthetic-0"), ("source", "synthetic-source-0"),
            ("warmups_per_side", 0), ("order", ["AB"] * 7),
            ("environment", {"os": "other"}), ("metrics", {}),
        ]:
            with self.subTest(key=key):
                invalid = block(2)
                invalid[key] = value
                with self.assertRaises(ValueError):
                    noise.audit([block(0), block(1), invalid])
        for value in (None, True, -1, float("nan"), float("inf")):
            invalid = block(2, b=[10] * 6 + [value])
            with self.assertRaises(ValueError):
                noise.audit([block(0), block(1), invalid])
        with self.assertRaises(ValueError):
            noise.audit([block(0), block(1)])

    def test_changed_metric_and_unit(self):
        for key, value in [("domain", "geometry"), ("unit", "bytes"),
                           ("absolute_floor", 1), ("relative_floor", 0.5),
                           ("a", [10] * 6)]:
            invalid = block(2)
            invalid["metrics"]["eval"][key] = value
            with self.assertRaises(ValueError):
                noise.audit([block(0), block(1), invalid])

    def test_engine_import_reuses_exact_contract(self):
        raw = {"samples": engine.SAMPLES, "absolute_threshold_ms": engine.ABS_MS,
               "relative_threshold": engine.RELATIVE,
               "profile": "cargo test (not release)", "platform": "synthetic",
               "rustc": "synthetic", "logical_cpus": 2,
               "base_sha": "a" * 40, "candidate_sha": "a" * 40,
               "metrics": {f"{n}.{k}": engine.classify([10] * 7, [13] * 7)
                           for n, (_, keys) in engine.PATTERNS.items() for k in keys}}
        meta = block(0)
        imported = noise.engine_block(raw, "c" * 64, meta)
        self.assertEqual(len(imported["metrics"]), 19)
        invalid = copy.deepcopy(raw)
        next(iter(invalid["metrics"].values()))["status"] = "pass"
        with self.assertRaises(ValueError):
            noise.engine_block(invalid, "c" * 64, meta)

    def test_target_directories_must_not_overlap(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            noise.separate_targets(root / "a", root / "b")
            for a, b in ((root / "a", root / "a"),
                         (root / "a", root / "a" / "nested"),
                         (root / "a" / "nested", root / "a")):
                with self.assertRaises(ValueError):
                    noise.separate_targets(a, b)

    def test_file_no_overwrite_and_duplicate_keys(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "evidence.json"
            noise.save(path, block(0))
            self.assertEqual(noise.load(path), block(0))
            with self.assertRaises(FileExistsError):
                noise.save(path, block(1))
            path.write_text('{"x":1,"x":2}', encoding="utf-8")
            with self.assertRaises(ValueError):
                noise.load(path)
            path.write_text('{"x":NaN}', encoding="utf-8")
            with self.assertRaises(ValueError):
                noise.load(path)


if __name__ == "__main__":
    unittest.main()
