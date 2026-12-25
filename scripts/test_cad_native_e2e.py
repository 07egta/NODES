"""Synthetic harness tests only. No CAD, real AI, or physical Windows claim."""
import json
from pathlib import Path
import tempfile
import unittest

import cad_native_e2e as harness

TARGET = "a" * 40


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / "run"
        harness.init(self.root, TARGET, "synthetic", "test-only", "fake hardware")
        self.spec = harness.gates()

    def put(self, name, value):
        path = self.root / name
        if isinstance(value, dict):
            harness.write_json(path, value)
        else:
            path.write_text(value, encoding="utf-8")
        return name

    def observations(self, gate):
        return {key: rule.get("equals", rule.get("value"))
                for key, rule in self.spec[gate]["expected"].items()}

    def artifacts(self, gate):
        extensions = {"video": ".mp4", "screenshot": ".png", "project": ".morph",
                      "box_step": ".step", "part_step": ".step", "surface_step": ".step",
                      "box_stl": ".stl", "part_stl": ".stl", "stl_oracle": ".json"}
        roles = {role: self.put(gate + "-" + role + extensions.get(role, ".txt"),
                                "SYNTHETIC " + gate + " " + role)
                 for role in self.spec[gate]["roles"]}
        if gate == "export":
            obs = self.observations(gate)
            meshes = {}
            for role, dim, volume_key in (
                ("box_stl", [50, 30, 20], "stl_box_volume_mm3"),
                ("part_stl", [60, 40, 12], "stl_part_volume_mm3"),
            ):
                meshes[role] = {"sha256": harness.digest(self.root / roles[role])["sha256"],
                                "dimensions": dim, "signed_volume_mm3": obs[volume_key],
                                "boundary_edges": 0, "nonmanifold_edges": 0,
                                "orientation_conflicts": 0}
            self.put(roles["stl_oracle"], {"source_sha": TARGET, "oracle_script_sha256": "b"*64,
                                           "meshes": meshes})
        if gate == "shared_1041":
            self.put(roles["upstream_report"], {"source_revision": TARGET,
                     "schema_version": 1, "run_id": "synthetic-run", "case": "synthetic",
                     "model": "fake-model", "client_version": "test-only",
                     "mode": "real_opencode", "status": "reviewed_pass", "os": "Windows FAKE",
                     "elapsed_s": 1.0, "metrics": {"tool_calls": 1, "client_errors": 0,
                     "malformed_events": 0, "tokens_by_category": {
                         k: 0 for k in ("input", "output", "reasoning", "cache_read", "cache_write")}},
                     "operator_review": {"reviewer": "synthetic", "report_sha256": "e"*64,
                         "checks": self.reviewed(harness.AI_REVIEW_CHECKS)}})
            native = self.artifacts("ai_same_session")
            self.put(roles["session_link"], {"schema": 1, "source_sha": TARGET,
                     "upstream_run_id": "synthetic-run",
                     "upstream_report_sha256": harness.digest(
                         self.root / roles["upstream_report"])["sha256"],
                     **{"native_" + role + "_sha256": harness.digest(
                         self.root / native[role])["sha256"]
                        for role in ("mcp_log", "project", "video")},
                     "session_ref": "fake session", "document_ref": "fake document",
                     "reviewer": "synthetic", "evidence": "synthetic correspondence"})
        if gate == "shared_1049":
            self.put(roles["upstream_report"], {"schema": 1, "issue": 1049,
                     "source_sha": TARGET, "mode": "physical_windows",
                     "reviewer": "synthetic", "report_reference": "synthetic report",
                     "checks": self.reviewed(harness.NATIVE_1049_GATES)})
        if gate == "quality_ci":
            self.put(roles["quality_log"], {"schema": 1, "source_sha": TARGET,
                     "commands": {key: {"tested_sha": TARGET, "exit_code": 0,
                                         "evidence": "synthetic log"}
                                  for key in harness.QUALITY_COMMANDS}})
            self.put(roles["ci_reference"], {"schema": 1, "source_sha": TARGET,
                     "jobs": {key: {"workflow": "Check", "run_id": 1, "conclusion": "success",
                                    "tested_sha": TARGET, "evidence": "synthetic checkout log"}
                              for key in ("linux", "windows")}})
        return roles

    @staticmethod
    def reviewed(keys):
        return {key: {"passed": True, "evidence": "synthetic"} for key in keys}

    def pass_gate(self, gate, obs=None, names=None):
        harness.record(self.root, gate, "pass", "synthetic evidence",
                       self.observations(gate) if obs is None else obs,
                       self.artifacts(gate) if names is None else names, 1.0, 4096)

    def result(self, gate):
        return harness.check(self.root)["results"][gate]["status"]

    def test_initial_unverified_and_no_close(self):
        report = harness.check(self.root)
        self.assertEqual(len(report["results"]), 23)
        self.assertTrue(all(x["status"] == "unverified" for x in report["results"].values()))
        self.assertFalse(report["parent_close_authorized"])

    def test_independent_analytic_oracles(self):
        import math
        part = self.observations("part_fillet")["volume_mm3"]
        self.assertAlmostEqual(part, 60*40*12 - 25*math.pi*12 - (4-math.pi)*12)
        self.assertEqual(self.observations("box_edit")["volume_mm3"], 50*30*20)
        self.assertEqual(self.observations("box_create")["volume_mm3"], 40*30*20)

    def test_numeric_and_boolean_mismatch(self):
        obs = self.observations("box_create")
        obs["volume_mm3"] = 23999
        obs["closed"] = 1
        self.pass_gate("box_create", obs)
        result = harness.check(self.root)["results"]["box_create"]
        self.assertEqual(result["status"], "invalid")
        self.assertEqual(len(result["errors"]), 2)

    def test_missing_artifact_and_wrong_extension(self):
        self.pass_gate("startup", names={})
        self.assertEqual(self.result("startup"), "invalid")
        self.put("bad.txt", "fake")
        with self.assertRaises(ValueError):
            harness.artifact(self.root, "screenshot", "bad.txt")

    def test_changed_artifact_and_immutable_result(self):
        names = self.artifacts("startup")
        self.pass_gate("startup", names=names)
        self.assertEqual(self.result("startup"), "pass")
        self.put(names["video"], "changed")
        self.assertEqual(self.result("startup"), "invalid")
        with self.assertRaises(ValueError):
            self.pass_gate("startup", names=names)

    def test_path_escape(self):
        outside = self.root.parent / "outside.txt"
        outside.write_text("private", encoding="utf-8")
        for name in ("../outside.txt", str(outside), "C:/outside.txt", r"..\outside.txt"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                harness.safe(self.root, name)

    def test_failed_and_blocked_remain_visible(self):
        harness.record(self.root, "box_create", "fail", "command failed", {}, {})
        harness.record(self.root, "part_fillet", "unverified", "not integrated", {}, {})
        self.assertEqual(self.result("box_create"), "fail")
        self.assertEqual(self.result("part_fillet"), "unverified")

    def test_stl_reuse_and_wrong_file(self):
        names = self.artifacts("export")
        report = harness.read_json(self.root / names["stl_oracle"])
        report["meshes"]["part_stl"]["sha256"] = "0"*64
        self.put(names["stl_oracle"], report)
        self.pass_gate("export", names=names)
        self.assertEqual(self.result("export"), "invalid")

    def test_upstream_mock_not_accepted(self):
        names = self.artifacts("shared_1041")
        report = harness.read_json(self.root / names["upstream_report"])
        report["mode"] = "deterministic_cli"
        self.put(names["upstream_report"], report)
        self.pass_gate("shared_1041", names=names)
        self.assertEqual(self.result("shared_1041"), "invalid")

    def test_mixed_revision_rejected(self):
        self.pass_gate("startup")
        path = self.root / "manifest.json"
        manifest = harness.read_json(path)
        manifest["results"]["startup"]["source_sha"] = "f"*40
        harness.write_json(path, manifest)
        self.assertEqual(self.result("startup"), "invalid")

    def test_all_synthetic_passes_and_review_never_authorize_parent(self):
        for gate in self.spec:
            self.pass_gate(gate)
        report = harness.check(self.root)
        self.assertTrue(all(x["status"] == "pass" for x in report["results"].values()), report)
        audit = self.root / "audit.json"
        harness.write_json(audit, {"manifest_sha256": report["manifest_sha256"],
            "reviewer": "fake reviewer", "package_provenance": "fake package",
            "checks": {gate: {"passed": True, "evidence": "fake"} for gate in self.spec}})
        checked = harness.check(self.root, audit)
        self.assertEqual(checked["status"], "synthetic_only")
        self.assertFalse(checked["parent_close_authorized"])
        tampered = harness.read_json(audit)
        tampered["manifest_sha256"] = "0"*64
        harness.write_json(audit, tampered)
        self.assertTrue(harness.check(self.root, audit)["review_errors"])

    def test_nonfinite_and_duplicate_json(self):
        path = self.root / self.put("bad.json", '{"x":1,"x":2}')
        with self.assertRaises(ValueError):
            harness.read_json(path)
        path.write_text('{"x":NaN}', encoding="utf-8")
        with self.assertRaises(ValueError):
            harness.read_json(path)

    def test_shared_native_wrong_revision_rejected(self):
        names = self.artifacts("shared_1049")
        report = harness.read_json(self.root / names["upstream_report"])
        report["source_sha"] = "f"*40
        self.put(names["upstream_report"], report)
        self.pass_gate("shared_1049", names=names)
        self.assertEqual(self.result("shared_1049"), "invalid")

    def test_shared_native_incomplete_review_rejected(self):
        names = self.artifacts("shared_1049")
        report = harness.read_json(self.root / names["upstream_report"])
        del report["checks"]["real_ghx"]
        self.put(names["upstream_report"], report)
        self.pass_gate("shared_1049", names=names)
        self.assertEqual(self.result("shared_1049"), "invalid")

    def test_ai_generic_report_does_not_prove_native_session(self):
        self.pass_gate("shared_1041")
        self.assertEqual(self.result("shared_1041"), "invalid")
        self.pass_gate("ai_same_session")
        self.assertEqual(self.result("shared_1041"), "pass")

    def test_ai_incomplete_review_rejected(self):
        self.pass_gate("ai_same_session")
        names = self.artifacts("shared_1041")
        report = harness.read_json(self.root / names["upstream_report"])
        del report["operator_review"]["checks"]["gui_selected_session_sync"]
        self.put(names["upstream_report"], report)
        self.pass_gate("shared_1041", names=names)
        self.assertEqual(self.result("shared_1041"), "invalid")

    def test_ai_same_session_wrong_run_or_artifact_rejected(self):
        self.pass_gate("ai_same_session")
        names = self.artifacts("shared_1041")
        link = harness.read_json(self.root / names["session_link"])
        link["upstream_run_id"] = "another-run"
        link["native_project_sha256"] = "0"*64
        self.put(names["session_link"], link)
        self.pass_gate("shared_1041", names=names)
        self.assertEqual(self.result("shared_1041"), "invalid")

    def test_quality_merge_checkout_mismatch_rejected(self):
        names = self.artifacts("quality_ci")
        report = harness.read_json(self.root / names["ci_reference"])
        report["jobs"]["windows"]["tested_sha"] = "f"*40
        self.put(names["ci_reference"], report)
        self.pass_gate("quality_ci", names=names)
        self.assertEqual(self.result("quality_ci"), "invalid")

    def test_quality_failed_command_rejected(self):
        names = self.artifacts("quality_ci")
        report = harness.read_json(self.root / names["quality_log"])
        report["commands"][harness.QUALITY_COMMANDS[2]]["exit_code"] = 1
        self.put(names["quality_log"], report)
        self.pass_gate("quality_ci", names=names)
        self.assertEqual(self.result("quality_ci"), "invalid")

    def test_gui_metrics_no_imputed_values(self):
        self.pass_gate("node_reference")
        harness.record(self.root, "bake", "fail", "failed after operation", {}, {}, 2.0, 8192)
        report = harness.check(self.root)
        self.assertEqual(report["results"]["bake"]["status"], "fail")
        self.assertEqual(report["gui_metrics"]["mixed"]["duration_s"],
                         {"measured": 2, "missing": 1, "min": 1.0, "max": 2.0})
        self.assertEqual(report["gui_metrics"]["mixed"]["process_peak_working_set_bytes"]["max"], 8192)
        self.assertIsNone(report["gui_metrics"]["direct"]["duration_s"]["max"])

    def test_mixed_gate_requires_gui_metrics(self):
        harness.record(self.root, "node_reference", "pass", "missing measurements",
                       self.observations("node_reference"), self.artifacts("node_reference"))
        self.assertEqual(self.result("node_reference"), "invalid")

    def test_package_sha_mismatch_rejected(self):
        binary = self.root / self.put("NODES3D.exe", "fake binary")
        build = self.root / self.put("BUILD-INFO.txt", "Commit: " + "f"*40)
        with self.assertRaises(ValueError):
            harness.init(self.root / "another", TARGET, "synthetic", "test", "fake", binary, build)


if __name__ == "__main__":
    unittest.main()
