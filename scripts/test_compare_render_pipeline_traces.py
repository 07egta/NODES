import json
import tempfile
import unittest
from pathlib import Path

from compare_render_pipeline_traces import compare, present_intervals, trace_counts


def trace(recreate=False):
    calls = ["glCreateShader(type = GL_VERTEX_SHADER)", "glLinkProgram(program = 1)",
             "SwapBuffers(hdc = 0x1)"]
    if recreate:
        calls += ["glCreateProgram()", "glLinkProgram(program = 2)"]
    calls += ["SwapBuffers(hdc = 0x1)"] * 100
    return [f"{i} {call}\n" for i, call in enumerate(calls)]


def rows(value="10"):
    return [{"Application": "nodes.exe", "ProcessID": "123", "SwapChainAddress": "1",
             "MsBetweenPresents": value} for _ in range(101)]


class CaptureTests(unittest.TestCase):
    def test_startup_and_warm_counts(self):
        cold = trace_counts(trace(), 1, 100)
        self.assertEqual(cold["startup_before_first_swap"]["glCreateShader"], 1)
        self.assertEqual(sum(cold["measured"].values()), 0)
        self.assertEqual(trace_counts(trace(True), 1, 100)["measured"]["glLinkProgram"], 1)

    def test_warmup_and_end_boundaries(self):
        calls = ["glCreateShader(type = GL_VERTEX_SHADER)", "glLinkProgram(program = 1)",
                 "SwapBuffers(hdc = 0x1)", "glCreateProgram()", "SwapBuffers(hdc = 0x1)",
                 "glGenProgramPipelines(n = 1)", "SwapBuffers(hdc = 0x1)",
                 "glLinkProgram(program = 2)", "SwapBuffers(hdc = 0x1)"]
        result = trace_counts((f"{i} {call}\n" for i, call in enumerate(calls)), 2, 1)
        self.assertEqual(result["measured"]["glGenProgramPipelines"], 1)
        self.assertEqual(sum(result["measured"].values()), 1)

    def test_trace_rejects_short_missing_startup_and_other_target(self):
        for bad in (trace()[:-1], trace()[2:],
                    trace()[:3] + ["3 SwapBuffers(hdc = 0x2)\n"] + trace()[4:]):
            with self.assertRaises(ValueError):
                trace_counts(bad, 1, 100)

    def test_present_quantiles(self):
        data = rows()
        for row in data[-6:]:
            row["MsBetweenPresents"] = "40"
        result = present_intervals(data, 1, 100)
        self.assertEqual((result["p50_ms"], result["p95_ms"], result["max_ms"]), (10, 40, 40))
        self.assertEqual(result["over_33_33_ms"], 6)

    def test_present_rejects_invalid_incomplete_or_mixed(self):
        mixed = rows()
        mixed[3]["ProcessID"] = "456"
        missing = rows()
        missing[3]["SwapChainAddress"] = None
        for bad in (rows("nan"), rows("0"), rows()[:-1], mixed, missing):
            with self.assertRaises(ValueError):
                present_intervals(bad, 1, 100)

    def test_compare_and_mismatch(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "before.txt").write_text("".join(trace(True)), encoding="utf-8")
            (root / "after.txt").write_text("".join(trace()), encoding="utf-8")
            (root / "present.csv").write_text(
                "Application,ProcessID,SwapChainAddress,MsBetweenPresents\n" +
                "nodes.exe,123,1,10\n" * 101, encoding="utf-8")
            meta = dict(sha="a" * 40, scenario="mode-switch", adapter="fixture", driver="fixture",
                        resolution="100x100", settings="fixture", capture_protocol="fixture",
                        frames=100, trace_warmup=1, present_warmup=1,
                        trace="before.txt", present_csv="present.csv")
            before, after = root / "before.json", root / "after.json"
            before.write_text(json.dumps(meta), encoding="utf-8")
            meta.update(sha="b" * 40, trace="after.txt")
            after.write_text(json.dumps(meta), encoding="utf-8")
            self.assertEqual(compare(before, after)["warm_gl_call_delta"]["glLinkProgram"], -1)
            meta["driver"] = "different"
            after.write_text(json.dumps(meta), encoding="utf-8")
            with self.assertRaises(ValueError):
                compare(before, after)


if __name__ == "__main__":
    unittest.main()
