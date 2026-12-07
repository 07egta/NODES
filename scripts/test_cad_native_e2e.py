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
                     "mode": "real_opencode", "status": "reviewed_pass", "os": "Windows FAKE",
                     "operator_review": {"reviewer": "synthetic"}})
        return roles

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

    def test_package_sha_mismatch_rejected(self):
        binary = self.root / self.put("NODES.exe", "fake binary")
        build = self.root / self.put("BUILD-INFO.txt", "Commit: " + "f"*40)
        with self.assertRaises(ValueError):
            harness.init(self.root / "another", TARGET, "synthetic", "test", "fake", binary, build)


if __name__ == "__main__":
    unittest.main()
