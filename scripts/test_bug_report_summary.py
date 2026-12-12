#!/usr/bin/env python3
"""Synthetic artifact contracts; no actual user data or GPU required."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from bug_report_summary import MAX_BYTES, project_report, read_json, read_text

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "tests/fixtures/bug_report/privacy.json"


class BugReportPrivacy(unittest.TestCase):
    def setUp(self):
        self.fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))

    def test_exact_allowlist(self):
        report = project_report(**self.fixture)
        self.assertEqual(report, {
            "schema": 1, "package_version": "0.1.0",
            "build_commit": "0123456789abcdef0123456789abcdef01234567",
            "os": "windows", "architecture": "x86_64",
            "gpu": {"source": "vector_add_compute_adapter", "device_type": "integrated_gpu",
                    "backend": "gl", "software": False, "reported_vendor_hint": "intel",
                    "execution": "cpu_fallback", "fallback": "device_lost"},
            "errors": {"startup": "graphics_startup_or_runtime", "diagnose": "evaluation_failed"},
        })
        self.assertNotIn("PRIVATE_", json.dumps(report))

    def test_missing_and_malformed_are_not_success(self):
        empty = project_report()
        self.assertEqual(empty["errors"], {"startup": "unknown", "diagnose": "unknown"})
        self.assertEqual(empty["gpu"]["device_type"], "unknown")
        self.assertIsNone(empty["gpu"]["software"])
        self.assertEqual(project_report(log="PRIVATE_TOKEN\nNODES 0.1.0 / windows x86_64"), empty)
        self.assertEqual(project_report(vector={"ok": True}, diagnose={"ok": True}), empty)

    def test_unknown_strings_and_conflicting_metadata(self):
        f = self.fixture
        f["profile"]["os"] = "linux"
        f["profile"]["package_version"] = "9.9.9"
        f["build"] = "NODES development build\nCommit: PRIVATE_TOKEN"
        f["vector"]["result"]["adapter"]["device_type"] = "PRIVATE_TOKEN"
        f["diagnose"]["error"]["code"] = "PRIVATE_TOKEN"
        report = project_report(**f)
        self.assertEqual(report["os"], "conflict")
        self.assertEqual(report["package_version"], "conflict")
        self.assertEqual(report["build_commit"], "unknown")
        self.assertEqual(report["gpu"]["device_type"], "unknown")
        self.assertEqual(report["errors"]["diagnose"], "cli_error")
        self.assertNotIn("PRIVATE_", json.dumps(report))

    def test_success_and_software_are_explicit(self):
        f = self.fixture
        f["vector"]["result"]["adapter"].update(device_type="cpu", software=True, name="Mesa llvmpipe")
        f["diagnose"] = {"cli_version": 1, "api_version": 1, "command": "diagnose", "ok": True,
                         "result": {"diagnostics": {"schema_version": 1, "graph_error": None,
                                                    "summary": {"complete": True, "cancelled": False, "failed_count": 0}}}}
        report = project_report(**f)
        self.assertEqual(report["gpu"]["device_type"], "cpu")
        self.assertIs(report["gpu"]["software"], True)
        self.assertEqual(report["errors"]["diagnose"], "no_evaluation_error")
        f["diagnose"]["result"]["diagnostics"]["summary"]["cancelled"] = True
        self.assertEqual(project_report(**f)["errors"]["diagnose"], "unknown")
        f["vector"]["result"]["adapter"]["software"] = False
        self.assertIsNone(project_report(**f)["gpu"]["software"])
        f["vector"]["result"]["adapter"] = None
        self.assertEqual(project_report(**f)["gpu"]["device_type"], "unknown")

    def test_manifest_is_build_not_runtime_metadata(self):
        manifest = {"schema": 1, "product": "NODES", "version": "0.1.0",
                    "source_sha": "a" * 40, "target": "x86_64-pc-windows-msvc", "files": {"PRIVATE_PATH": {}}}
        report = project_report(manifest=manifest)
        self.assertEqual(report["package_version"], "0.1.0")
        self.assertEqual(report["build_commit"], "a" * 40)
        self.assertEqual(report["os"], "unknown")
        self.assertNotIn("PRIVATE_", json.dumps(report))
        self.assertEqual(project_report(build=self.fixture["build"], manifest=manifest)["build_commit"], "conflict")

    def test_local_cli_is_read_only_and_bounded(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            f = self.fixture
            paths = []
            for key, flag in (("log", "startup-log"), ("profile", "ui-profile"), ("build", "build-info"),
                              ("vector", "vector-json"), ("diagnose", "diagnose-json")):
                path = base / key
                value = f[key] if isinstance(f[key], str) else json.dumps(f[key])
                path.write_text(value, encoding="utf-8-sig")
                paths += ["--" + flag, str(path)]
            before = {p.name: p.read_bytes() for p in base.iterdir()}
            result = subprocess.run([sys.executable, str(ROOT / "scripts/bug_report_summary.py"), *paths],
                                    capture_output=True, text=True, check=True)
            self.assertEqual(json.loads(result.stdout), project_report(**f))
            self.assertEqual(result.stderr, "")
            self.assertEqual(before, {p.name: p.read_bytes() for p in base.iterdir()})
            bad = base / "bad"
            bad.write_bytes(b"\xff")
            self.assertIsNone(read_text(bad))
            self.assertEqual(read_json(bad), {})
            bad.write_text('{"x":1,"x":2}', encoding="utf-8")
            self.assertEqual(read_json(bad), {})
            bad.write_text('{"x":NaN}', encoding="utf-8")
            self.assertEqual(read_json(bad), {})
            bad.write_bytes(b"{" + b"x" * MAX_BYTES)
            self.assertIsNone(read_text(bad))
            self.assertEqual(read_json(base / "missing"), {})
            self.assertIsNone(read_text(base))
            invalid = subprocess.run([sys.executable, str(ROOT / "scripts/bug_report_summary.py"),
                                      "--PRIVATE_TOKEN"], capture_output=True, text=True)
            self.assertEqual(invalid.returncode, 2)
            self.assertNotIn("PRIVATE_TOKEN", invalid.stderr)
            self.assertEqual(invalid.stdout, "")


if __name__ == "__main__":
    unittest.main()
