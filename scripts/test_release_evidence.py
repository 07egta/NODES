import hashlib
import io
import json
import unittest
import zipfile

from release_evidence import REPORT, verify_evidence

SHA = "a" * 40
LOCK = hashlib.sha256(b"fixture-lock").hexdigest()
TARGET = "x86_64-pc-windows-msvc"


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.report = {
            "schema_version": 1, "generator": "scripts/audit_dependencies.py",
            "metadata_format_version": 1, "cargo_lock_sha256": LOCK,
            "counts": {"packages": 1, "lock_packages_absent_from_metadata": 0},
            "packages": [{"name": "fixture"}], "lock_packages_absent_from_metadata": [],
            "evidence_boundaries": {"license_declarations_are_legal_approval": False,
                                    "registry_archives_rehashed": False,
                                    "license_text_completeness_claimed": False},
        }
        self.manifest = {"files": {"Cargo.lock": {"sha256": LOCK}},
                         "source_sha": SHA, "target": TARGET}
        self.info = f"NODES development build\r\nCommit: {SHA}\r\nTarget: {TARGET}\r\n"

    def check(self, expected=LOCK, raw=None, include_report=True):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as archive:
            archive.writestr("BUILD-INFO.txt", self.info.encode("utf-8-sig"))
            if include_report:
                archive.writestr(REPORT, json.dumps(self.report) if raw is None else raw)
        with zipfile.ZipFile(buf) as archive:
            verify_evidence(archive, self.manifest, expected)

    def test_valid(self):
        self.check()

    def test_wrong_lock(self):
        with self.assertRaisesRegex(ValueError, "differs from checkout"):
            self.check("b" * 64)

    def test_invalid_lock(self):
        with self.assertRaisesRegex(ValueError, "lowercase SHA-256"):
            self.check("bad")

    def test_stale_report(self):
        self.report["cargo_lock_sha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "does not match"):
            self.check()

    def test_missing_report(self):
        with self.assertRaisesRegex(ValueError, "missing release evidence"):
            self.check(include_report=False)

    def test_duplicate_json(self):
        with self.assertRaisesRegex(ValueError, "duplicate JSON"):
            self.check(raw='{"schema_version":1,"schema_version":1}')

    def test_wrong_source(self):
        self.info = self.info.replace(SHA, "b" * 40)
        with self.assertRaisesRegex(ValueError, "Commit mismatch"):
            self.check()

    def test_duplicate_source(self):
        self.info += f"commit: {SHA}\n"
        with self.assertRaisesRegex(ValueError, "Commit mismatch"):
            self.check()

    def test_wrong_target(self):
        self.info = self.info.replace(TARGET, "linux")
        with self.assertRaisesRegex(ValueError, "Target mismatch"):
            self.check()

    def test_invalid_counts(self):
        self.report["counts"]["packages"] = True
        with self.assertRaisesRegex(ValueError, "inconsistent"):
            self.check()

    def test_false_approval(self):
        self.report["evidence_boundaries"]["license_declarations_are_legal_approval"] = True
        with self.assertRaisesRegex(ValueError, "boundaries"):
            self.check()

    def test_old_schema(self):
        self.report["schema_version"] = True
        with self.assertRaisesRegex(ValueError, "schema"):
            self.check()


if __name__ == "__main__":
    unittest.main()
