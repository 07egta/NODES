import json
import tempfile
import unittest
from pathlib import Path

from compare_render_pipeline_traces import GROUPS, compare, present_intervals, receipt_counts


def receipt(sha="a" * 40, recreate=False):
    frames = [dict(end_call=i + 1, **dict.fromkeys(GROUPS, 0)) for i in range(100)]
    if recreate:
        frames[0]["program_create_calls"] = frames[0]["program_link_calls"] = 1
    return dict(declared_build_sha=sha, scenario="mode-switch", start_swap=0, end_swap=100,
                frames=100, per_frame=frames, external_frame_timing=None,
                totals={key: sum(f[key] for f in frames) for key in GROUPS})


def rows(value="10"):
    return [{"Application": "nodes.exe", "ProcessID": "123", "SwapChainAddress": "1",
             "MsBetweenPresents": value} for _ in range(101)]


class CaptureTests(unittest.TestCase):
    meta = dict(sha="a" * 40, scenario="mode-switch", frames=100)

    def test_receipt_counts(self):
        self.assertEqual(receipt_counts(receipt(recreate=True), self.meta)["totals"]["program_link_calls"], 1)
        self.assertEqual(sum(receipt_counts(receipt(), self.meta)["totals"].values()), 0)

    def test_receipt_rejects_mismatch_and_corruption(self):
        wrong_sha, wrong_scenario, wrong_sum, wrong_order, wrong_count = [receipt() for _ in range(5)]
        wrong_sha["declared_build_sha"] = "b" * 40
        wrong_scenario["scenario"] = "steady"
        wrong_sum["totals"]["program_link_calls"] = 1
        wrong_order["per_frame"][2]["end_call"] = 2
        wrong_count["per_frame"][2]["shader_create_calls"] = -1
        for bad in (wrong_sha, wrong_scenario, wrong_sum, wrong_order, wrong_count):
            with self.assertRaises(ValueError):
                receipt_counts(bad, self.meta)

    def test_receipt_rejects_context_recreation_or_traced_timing(self):
        context, timing = receipt(), receipt()
        context["per_frame"][0]["context_create_calls"] = context["totals"]["context_create_calls"] = 1
        timing["external_frame_timing"] = {"median_ms": 10}
        for bad in (context, timing):
            with self.assertRaises(ValueError):
                receipt_counts(bad, self.meta)

    def test_present_quantiles(self):
        data = rows()
        for row in data[-6:]:
            row["MsBetweenPresents"] = "40"
        result = present_intervals(data, 1, 100, "nodes.exe")
        self.assertEqual((result["p50_ms"], result["p95_ms"], result["max_ms"]), (10, 40, 40))
        self.assertEqual(result["over_33_33_ms"], 6)

    def test_present_rejects_invalid_incomplete_or_mixed(self):
        mixed, missing, other = rows(), rows(), rows()
        mixed[3]["ProcessID"] = "456"
        missing[3]["SwapChainAddress"] = None
        other[3]["Application"] = "other.exe"
        for bad in (rows("nan"), rows("0"), rows()[:-1], mixed, missing, other):
            with self.assertRaises(ValueError):
                present_intervals(bad, 1, 100, "nodes.exe")

    def test_compare_and_mismatch(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "before-gl.json").write_text(json.dumps(receipt(recreate=True)), encoding="utf-8")
            (root / "after-gl.json").write_text(json.dumps(receipt("b" * 40)), encoding="utf-8")
            (root / "present.csv").write_text(
                "Application,ProcessID,SwapChainAddress,MsBetweenPresents\n" +
                "nodes.exe,123,1,10\n" * 101, encoding="utf-8")
            meta = dict(sha="a" * 40, scenario="mode-switch", adapter="fixture", driver="fixture",
                        resolution="100x100", settings="fixture", capture_protocol="fixture",
                        application="nodes.exe", frames=100, trace_warmup=1, present_warmup=1,
                        gl_receipt="before-gl.json", present_csv="present.csv")
            before, after = root / "before.json", root / "after.json"
            before.write_text(json.dumps(meta), encoding="utf-8")
            meta.update(sha="b" * 40, gl_receipt="after-gl.json")
            after.write_text(json.dumps(meta), encoding="utf-8")
            result = compare(before, after)
            self.assertEqual(result["warm_gl_call_delta"]["program_link_calls"], -1)
            self.assertEqual(result["present_interval_delta_ms"]["p95_ms"], 0)
            meta["driver"] = "different"
            after.write_text(json.dumps(meta), encoding="utf-8")
            with self.assertRaises(ValueError):
                compare(before, after)


if __name__ == "__main__":
    unittest.main()
