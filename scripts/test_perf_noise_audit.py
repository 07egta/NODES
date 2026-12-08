"""Synthetic contracts, not measured NODES performance."""
import json
import unittest

from perf_noise_audit import classify, metrics, number, strict_json


class NoiseTests(unittest.TestCase):
    def test_calibration_and_pass(self):
        aa = [[10, 10.1]] * 7
        self.assertEqual(classify(aa, [[10, 11]] * 7, "ms")["status"], "no_detected_regression")

    def test_regression_and_disagreement(self):
        aa = [[10, 10]] * 7
        self.assertEqual(classify(aa, [[10, 13]] * 7, "ms")["status"], "regression")
        self.assertEqual(classify(aa, [[10, 13]] * 4 + [[10, 10]] * 3, "ms")["status"],
                         "inconclusive_pairs")

    def test_noise_and_drift_do_not_pass(self):
        aa = [[10, 14], [14, 10]] + [[10, 10]] * 5
        self.assertEqual(classify(aa, [[10, 15]] * 7, "ms")["status"], "inconclusive_noise")
        self.assertEqual(classify([[10, 10]] * 7, [[14, 18]] * 7, "ms")["status"],
                         "inconclusive_noise")

    def test_one_outlier_does_not_raise_threshold(self):
        aa = [[10, 100]] + [[10, 10]] * 6
        result = classify(aa, [[10, 13]] * 7, "ms")
        self.assertEqual(result["threshold"], 2.5)
        self.assertEqual(result["status"], "regression")

    def test_invalid_measurements(self):
        for value in (True, None, "1", -1, float("nan"), float("inf")):
            with self.subTest(value=value), self.assertRaises(ValueError):
                number(value)
        with self.assertRaises(ValueError):
            classify([[10, 10]] * 6, [[10, 10]] * 6, "ms")
        with self.assertRaises(ValueError):
            classify([[10, 10]] * 7, [[10, 10]] * 6, "ms")

    def test_geometry_raw_median_and_source_validation(self):
        row = {"name": "synthetic", "status": "MEASURED", "input": {"n": 3},
               "oracle": "synthetic", "expected": 3, "absolute_tolerance": 0,
               "warmup_operations": 1, "sample_count": 3, "operations_per_sample": 2,
               "samples_us_per_operation": [9, 1, 2]}
        data = {"status": "MEASURED", "schema_version": 1, "source_revision": "a" * 40,
                "results": [row]}
        values, fixture, unit = metrics("geometry", json.dumps(data), "a" * 40)
        self.assertEqual((values, unit), ({"synthetic": 2.0}, "us"))
        self.assertEqual(fixture["synthetic"]["input"], {"n": 3})
        with self.assertRaises(ValueError):
            metrics("geometry", json.dumps(data), "b" * 40)
        row["status"] = "INVALID_RESULT"
        with self.assertRaises(ValueError):
            metrics("geometry", json.dumps(data), "a" * 40)

    def test_strict_json_rejects_nonfinite_and_duplicate(self):
        for raw in ('{"x": NaN}', '{"x": 1, "x": 2}'):
            with self.assertRaises(ValueError):
                strict_json(raw)

    def test_ui_missing_fixture_is_not_zero(self):
        with self.assertRaises(ValueError):
            metrics("ui", "", "a" * 40)

    def test_coverage_missing_or_failed_is_not_zero(self):
        data = {"status": "MEASURED", "source_revision": "a" * 40,
                "workload_schema_version": 2, "samples": []}
        with self.assertRaises(ValueError):
            metrics("coverage", json.dumps(data), "a" * 40)


if __name__ == "__main__":
    unittest.main()
