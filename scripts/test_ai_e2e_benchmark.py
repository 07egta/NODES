#!/usr/bin/env python3
"""Synthetic-only harness tests; never evidence of real MCP, CLI or model success."""
import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import ai_e2e_benchmark as bench


FACES = [(0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7), (0, 1, 5), (0, 5, 4),
         (1, 2, 6), (1, 6, 5), (2, 3, 7), (2, 7, 6), (3, 0, 4), (3, 4, 7)]


def vertices(width):
    return [(0, 0, 0), (width, 0, 0), (width, 10, 0), (0, 10, 0),
            (0, 0, 12), (width, 0, 12), (width, 10, 12), (0, 10, 12)]


def stl(path, width):
    vs = vertices(width)
    data = bytearray(80) + struct.pack("<I", len(FACES))
    for face in FACES:
        xyz = [coord for i in face for coord in vs[i]]
        data.extend(struct.pack("<12fH", 0, 0, 0, *xyz, 0))
    path.write_bytes(data)


def model(path, width, transform=""):
    vs = "".join(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x, y, z in vertices(width))
    fs = "".join(f'<triangle v1="{a}" v2="{b}" v3="{c}"/>' for a, b, c in FACES)
    xml = (f'<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" unit="millimeter">'
           f'<resources><object id="1" type="model"><mesh><vertices>{vs}</vertices>'
           f'<triangles>{fs}</triangles></mesh></object></resources>'
           f'<build><item objectid="1" {transform}/></build></model>')
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("3D/3dmodel.model", xml)


def project(path, width, denominator):
    bench.write_json(path, {"schema_version": 1, "graph": {"nodes": [
        {"kind": "box", "id": 0, "params": {"width": width, "depth": 10, "height": 12},
         "inputs": {}},
        {"kind": "output", "id": 1, "params": {}, "inputs": {"geometry": 0}},
        {"kind": "divide", "id": 2, "params": {"a": 8, "b": denominator}, "inputs": {}},
    ]}})


class BenchmarkTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)

    def test_box_oracle_and_3mf_pair(self):
        for phase, width, denominator in (("before", 20, 1), ("after", 30, 2)):
            project(self.directory / f"{phase}.morph", width, denominator)
            stl(self.directory / f"{phase}.stl", width)
        model(self.directory / "after.3mf", 30)
        report = bench.check_pair("block", self.directory, require_3mf=True)
        self.assertAlmostEqual(report["initial"]["signed_volume_mm3"], 2400)
        self.assertAlmostEqual(report["final"]["signed_volume_mm3"], 3600)
        self.assertEqual(report["3mf"]["boundary_edges"], 0)
        self.assertEqual(report["final"]["dimensions"], [30, 10, 12])
        self.assertNotEqual(bench.triangle_signature(self.directory / "before.stl"),
                            bench.triangle_signature(self.directory / "after.stl"))

    def test_malformed_stl_and_nonfinite(self):
        p = self.directory / "bad.stl"
        stl(p, 30)
        p.write_bytes(p.read_bytes()[:-1])
        with self.assertRaises(ValueError):
            bench.inspect_stl(p)
        stl(p, float("nan"))
        with self.assertRaises(ValueError):
            bench.inspect_stl(p)

    def test_wrong_dimensions_and_transformed_3mf(self):
        p = self.directory / "box.stl"
        stl(p, 21)
        metrics, points = bench.inspect_stl(p)
        with self.assertRaises(ValueError):
            bench.check_shape("block", "initial", metrics, points)
        p = self.directory / "bad.3mf"
        model(p, 30, 'transform="1 0 0 0 1 0 0 0 1 0 0 0"')
        with self.assertRaises(ValueError):
            bench.inspect_3mf(p)

    def test_fixed_graph_parameters_and_output(self):
        for phase, width, denominator in (("before", 20, 1), ("after", 30, 2)):
            project(self.directory / f"{phase}.morph", width, denominator)
            stl(self.directory / f"{phase}.stl", width)
        p = self.directory / "after.morph"
        value = bench.read_json(p)
        value["graph"]["nodes"][0]["params"]["depth"] = 11
        p.write_text(json.dumps(value), encoding="utf-8")
        with self.assertRaises(ValueError):
            bench.check_pair("block", self.directory)

    def test_mock_jsonl_counts_and_unknown_usage(self):
        p = self.directory / "mock.jsonl"
        events = [
            {"type": "tool_use", "part": {"callID": "1", "tool": "nodes_edit",
                                         "state": {"status": "completed", "output": "日本"}}},
            {"type": "tool_use", "part": {"callID": "2", "tool": "nodes_evaluate",
                                         "state": {"status": "error", "output": "bad"}}},
            {"type": "step_finish", "part": {"tokens": {"input": 10, "output": 4, "reasoning": 2,
                                                        "cache": {"read": 3, "write": 0}}}},
        ]
        p.write_text("\n".join(json.dumps(e) for e in events), encoding="utf-8")
        metrics = bench.parse_opencode(p)
        self.assertEqual(metrics["tool_calls"], 2)
        self.assertEqual(metrics["tool_errors"], 1)
        self.assertEqual(metrics["recorded_tool_output_utf8_bytes"], 9)
        self.assertEqual(metrics["tokens_by_category"]["input"], 10)
        p.write_text('{"type":"step_finish","part":{}}\n', encoding="utf-8")
        metrics = bench.parse_opencode(p)
        self.assertIsNone(metrics["tokens_by_category"])
        self.assertIsNone(metrics["tool_calls"])

    def test_duplicate_json_and_no_overwrite(self):
        p = self.directory / "bad.json"
        p.write_text('{"x":1,"x":2}', encoding="utf-8")
        with self.assertRaises(ValueError):
            bench.read_json(p)
        with self.assertRaises(FileExistsError):
            bench.write_json(p, {})
        with self.assertRaises(FileExistsError):
            bench.new_directory(self.directory)

    def test_mock_review_needs_all_evidence_and_windows(self):
        p = self.directory / "report.json"
        a = self.directory / "audit.json"
        o = self.directory / "reviewed.json"
        record = {"mode": "real_opencode", "status": "needs_manual_review", "os": "Windows-test"}
        bench.write_json(p, record)
        audit = {"report_sha256": bench.digest(p), "reviewer": "synthetic test",
                 "checks": {key: {"passed": True, "evidence": "synthetic-only"} for key in bench.REVIEW_CHECKS}}
        missing = audit["checks"].pop("gui_selected_session_sync")
        bench.write_json(a, audit)
        with patch.object(bench, "verify_candidate"), self.assertRaises(ValueError):
            bench.review(p, a, o)
        audit["checks"]["gui_selected_session_sync"] = missing
        a.write_text(json.dumps(audit), encoding="utf-8")
        # This specific test isolates the human checklist; the manifest test below
        # checks evidence independently. No synthetic candidate counts as real AI.
        with patch.object(bench, "verify_candidate"):
            self.assertEqual(bench.review(p, a, o), "reviewed_pass")
        self.assertEqual(bench.read_json(p)["status"], "needs_manual_review")
        record["os"] = "Linux-test"
        p.write_text(json.dumps(record), encoding="utf-8")
        audit["report_sha256"] = bench.digest(p)
        a.write_text(json.dumps(audit), encoding="utf-8")
        with patch.object(bench, "verify_candidate"), self.assertRaises(ValueError):
            bench.review(p, a, self.directory / "linux-reviewed.json")

    def test_summary_disjoint_modes_and_duplicate_run(self):
        records = []
        for i, mode in enumerate(("deterministic_cli", "real_opencode")):
            p = self.directory / f"{i}.json"
            bench.write_json(p, {"run_id": str(i), "mode": mode, "case": "block", "source_revision": "a"*40,
                                 "os": "test", "client_sha256": "hash", "elapsed_s": 1,
                                 "status": "pass" if i == 0 else "needs_manual_review"})
            records.append(p)
        summary = bench.summarize(records)
        self.assertEqual(len(summary), 2)
        self.assertEqual(summary[0]["verified_pass_rate"], 1)
        self.assertIsNone(summary[1]["verified_pass_rate"])
        self.assertEqual(summary[1]["operator_reviewed_passes_over_all_attempts"], 0)
        with self.assertRaises(ValueError):
            bench.summarize([records[0], records[0]])

    def test_summary_reports_measured_zeros_and_missing_metrics(self):
        base = {"mode": "real_opencode", "case": "block", "source_revision": "a"*40,
                "os": "Windows-test", "client_sha256": "hash", "elapsed_s": 5,
                "status": "needs_manual_review", "machine": "AMD64", "logical_cpu_count": 8}
        records = []
        for i, extra in enumerate((
            {"metrics": {"tool_calls": 10, "tool_errors": 0,
                         "recorded_tool_output_utf8_bytes": 100,
                         "tokens_by_category": {"input": 40, "output": 10, "cache_read": 0}},
             "geometry": {"final": {"boundary_edges": 0, "signed_volume_mm3": 3600}},
             "commands": [{"name": "opencode", "elapsed_s": 2}]},
            {"metrics": {"tool_calls": 14, "tool_errors": 2,
                         "tokens_by_category": {"input": 60, "output": 20}},
             "commands": [{"name": "opencode", "elapsed_s": 4}]},
            {"status": "failed"},
        )):
            path = self.directory / f"metrics-{i}.json"
            bench.write_json(path, dict(base, run_id=str(i), **extra))
            records.append(path)
        group, = bench.summarize(records)
        metrics = group["measurements"]
        self.assertEqual(group["attempts"], 3)
        self.assertEqual(metrics["tool_calls"], {"measured": 2, "missing": 1, "median": 12,
                                                 "min": 10, "max": 14})
        self.assertEqual(metrics["tool_errors"]["median"], 1)
        self.assertEqual(metrics["tokens_by_category"]["input"]["median"], 50)
        self.assertEqual(metrics["tokens_by_category"]["cache_read"]["measured"], 1)
        self.assertEqual(metrics["tokens_by_category"]["cache_read"]["median"], 0)
        self.assertIsNone(metrics["tokens_by_category"]["reasoning"]["median"])
        self.assertEqual(metrics["opencode_run_elapsed_s"]["median"], 3)
        self.assertEqual(metrics["geometry_observed"]["final"]["boundary_edges"]["median"], 0)
        self.assertEqual(metrics["geometry_observed"]["final"]["signed_volume_mm3"]["missing"], 2)
        self.assertIsNone(group["verified_pass_rate"])

    def test_summary_rejects_synthetic_mode_and_mismatched_status(self):
        for i, (mode, status) in enumerate((("synthetic", "pass"), ("real_opencode", "pass"),
                                            ("deterministic_cli", "reviewed_pass"))):
            path = self.directory / f"invalid-{i}.json"
            bench.write_json(path, {"mode": mode, "status": status})
            with self.assertRaises(ValueError):
                bench.summarize([path])

    def test_evidence_manifest_detects_modified_and_missing_files(self):
        for name in bench.EVIDENCE_FILES:
            (self.directory / name).write_bytes(b"synthetic only")
        first = bench.evidence_manifest(self.directory)
        self.assertEqual(set(first), set(bench.EVIDENCE_FILES))
        (self.directory / "opencode.stdout").write_bytes(b"changed")
        self.assertNotEqual(bench.evidence_manifest(self.directory), first)
        (self.directory / "after.3mf").unlink()
        with self.assertRaises(ValueError):
            bench.evidence_manifest(self.directory)

    def test_candidate_rejects_unbound_or_missing_evidence(self):
        record = {"schema_version": 1, "mode": "real_opencode",
                  "status": "needs_manual_review", "case": "block",
                  "source_revision": "a"*40, "model": "test",
                  "client_sha256": "b"*64, "nodes_cli_sha256": "c"*64,
                  "config_sha256": "d"*64}
        for name in bench.EVIDENCE_FILES:
            (self.directory / name).write_bytes(b"synthetic only")
        with self.assertRaisesRegex(ValueError, "evidence"):
            bench.verify_candidate(record, self.directory)
        record["evidence_sha256"] = bench.evidence_manifest(self.directory)
        (self.directory / "connection.stdout").write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "evidence"):
            bench.verify_candidate(record, self.directory)

    def test_planned_suite_counts_missing_failed_and_wrong_sha(self):
        suite = bench.make_plan(self.directory / "suite", "a"*40, "provider/model", 3)
        result = bench.audit_suite(suite)
        self.assertEqual(result["planned"], 12)
        self.assertEqual(result["statuses"], {"missing": 12})
        self.assertFalse(result["complete"])
        record = {"schema_version": 1, "mode": "real_opencode", "status": "failed",
                  "case": "block", "source_revision": "a"*40, "model": "provider/model",
                  "os": "Windows-test", "run_id": "synthetic-1", "failure": "synthetic"}
        first = suite / "block-01"
        first.mkdir()
        bench.write_json(first / "report.json", record)
        second = suite / "block-02"
        second.mkdir()
        bench.write_json(second / "report.json", dict(record, source_revision="b"*40))
        third = suite / "block-03"
        third.mkdir()
        bench.write_json(third / "report.json", record)
        result = bench.audit_suite(suite)
        self.assertEqual(result["statuses"], {"missing": 9, "failed": 1, "invalid": 2})
        self.assertEqual(result["cases"]["block"]["recorded"], 1)
        self.assertFalse(result["all_reviewed_pass"])
        self.assertFalse(result["operator_attestations_authenticated"])

    def test_full_synthetic_evidence_and_review_tamper(self):
        # All files are manufactured test fixtures, NOT genuine client evidence.
        suite = bench.make_plan(self.directory / "suite", "a"*40, "provider/model", 3)
        folder = suite / "block-01"
        folder.mkdir()
        for phase, width, denominator in (("before", 20, 1), ("after", 30, 2)):
            project(folder / f"{phase}.morph", width, denominator)
            stl(folder / f"{phase}.stl", width)
            stl(folder / f"{phase}-verified.stl", width)
        model(folder / "after.3mf", 30)
        bench.write_json(folder / "opencode.json", {"synthetic": True})
        events = [
            {"type": "tool_use", "part": {"callID": "1", "tool": "nodes_test",
                "state": {"status": "completed", "output": "synthetic"}}},
            {"type": "step_finish", "part": {"tokens": {"input": 5, "output": 3,
                "reasoning": 0, "cache": {"read": 0, "write": 0}}}},
        ]
        logs = {"version": "synthetic-version", "connection": "synthetic connection",
                "opencode": "\n".join(json.dumps(e) for e in events)}
        for label in ("before_verify", "before_reexport", "after_verify", "after_reexport"):
            logs[label] = '{"ok":true}'
        commands = []
        for label, stdout in logs.items():
            (folder / (label + ".stdout")).write_bytes(stdout.encode("utf-8"))
            (folder / (label + ".stderr")).write_bytes(b"")
            commands.append({"name": label, "exit_code": 0, "elapsed_s": 1,
                             "stdout_bytes": len(stdout.encode("utf-8")), "stderr_bytes": 0})
        raw = folder / "report.json"
        record = {"schema_version": 1, "mode": "real_opencode", "status": "needs_manual_review",
                  "case": "block", "source_revision": "a"*40, "model": "provider/model",
                  "os": "Windows-synthetic", "run_id": "synthetic-1",
                  "client_sha256": "b"*64, "nodes_cli_sha256": "c"*64,
                  "config_sha256": bench.digest(folder / "opencode.json"),
                  "client_version": "synthetic-version", "commands": commands,
                  "metrics": bench.parse_opencode(folder / "opencode.stdout"),
                  "geometry": bench.check_pair("block", folder, require_3mf=True),
                  "evidence_sha256": bench.evidence_manifest(folder)}
        bench.write_json(raw, record)
        audit = folder / "audit.json"
        reviewed = folder / "reviewed.json"
        bench.write_json(audit, {"report_sha256": bench.digest(raw), "reviewer": "synthetic",
            "checks": {key: {"passed": True, "evidence": "manufactured fixture"}
                       for key in bench.REVIEW_CHECKS}})
        self.assertEqual(bench.review(raw, audit, reviewed), "reviewed_pass")
        result = bench.audit_suite(suite)
        self.assertEqual(result["statuses"], {"missing": 11, "reviewed_pass": 1})
        self.assertFalse(result["all_reviewed_pass"])
        self.assertFalse(result["operator_attestations_authenticated"])
        value = bench.read_json(reviewed)
        value["metrics"]["tool_calls"] = 999
        reviewed.write_text(json.dumps(value), encoding="utf-8")
        self.assertEqual(bench.audit_suite(suite)["statuses"], {"missing": 11, "invalid": 1})
        (folder / "after.stl").write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "evidence"):
            bench.verify_candidate(record, folder)

    def test_fixture_request_and_prompt(self):
        for case in bench.CASES:
            edits = bench.build_request(case)["edits"]
            self.assertTrue(any(e.get("kind") == "divide" for e in edits))
            self.assertIn("after.3mf", bench.prompt(case))
            self.assertTrue(any(e.get("kind") == "output" for e in edits))


if __name__ == "__main__":
    unittest.main()
