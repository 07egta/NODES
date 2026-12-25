"""Run with python scripts/test_release_archive.py (no Rust build required)."""
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import warnings
import zipfile

import release_archive as r
from release_evidence import REPORT

SHA = "a" * 40


class ReleaseArchiveTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.stage = self.root / "stage"
        self.stage.mkdir()
        for name in sorted(r.REQUIRED | {"examples/01.morph", "licenses/notice.txt", "はじめに.txt"}):
            path = self.stage / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode("utf-8"))
        self.data = r.metadata(SHA, "0.1.0", "rustc test", "cargo test")

    def pack(self, name="first.zip"):
        return r.pack(self.stage, self.root / name, self.data)

    def test_reproducible_unicode(self):
        first = self.pack()
        for path in self.stage.rglob("*"):
            os.utime(path, (1700000000, 1700000000))
        second = self.pack("second.zip")
        self.assertEqual(first.read_bytes(), second.read_bytes())
        result = r.verify(first, SHA)
        self.assertIn("はじめに.txt", result["files"])
        self.assertEqual(r.checksum_path(first).read_bytes(), r.checksum_line(first))

    def test_wrong_sha(self):
        with self.assertRaisesRegex(ValueError, "source SHA mismatch"):
            r.verify(self.pack(), "b" * 40)

    def test_missing_cli(self):
        (self.stage / "nodes-cli.exe").unlink()
        with self.assertRaisesRegex(ValueError, "missing files"):
            self.pack()
        self.assertFalse((self.root / "first.zip").exists())

    def test_stale_manifest(self):
        (self.stage / r.MANIFEST).write_text("{}")
        with self.assertRaisesRegex(ValueError, "stale manifest"):
            self.pack()

    def test_tampered_payload(self):
        source = self.pack()
        target = self.root / "tampered.zip"
        with zipfile.ZipFile(source) as old, zipfile.ZipFile(target, "w") as new:
            for name in old.namelist():
                content = b"bad" if name == "NODES3D.exe" else old.read(name)
                new.writestr(r.zipinfo(name), content)
        with self.assertRaisesRegex(ValueError, "hash or size mismatch"):
            r.verify(target, SHA)

    def test_duplicate_entry(self):
        source = self.pack()
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            with zipfile.ZipFile(source, "a") as z:
                z.writestr(r.zipinfo("NODES3D.exe"), b"duplicate")
        with self.assertRaisesRegex(ValueError, "duplicate ZIP path"):
            r.verify(source, SHA)

    def test_path_rejection(self):
        for names in (["../x"], ["/x"], ["C:/x"], ["dir/CON.txt"], ["x."],
                      ["x/y", "X/z"], ["x", "x/y"], ["x\\y"]):
            with self.subTest(names=names), self.assertRaises(ValueError):
                r.check_names(names)

    def test_output_in_staging(self):
        with self.assertRaisesRegex(ValueError, "outside staging"):
            r.pack(self.stage, self.stage / "test.zip", self.data)

    def test_no_overwrite(self):
        output = self.pack()
        before = output.read_bytes()
        with self.assertRaisesRegex(ValueError, "refusing to overwrite"):
            self.pack()
        self.assertEqual(before, output.read_bytes())

    def test_publish_failure_leaves_no_partial_pair_and_allows_retry(self):
        replace = Path.replace
        for name, fail_checksum in (("sidecar-error.zip", True), ("archive-error.zip", False)):
            output = self.root / name
            checksum = r.checksum_path(output)
            # pack() resolves its output, so compare against the resolved target
            # (Windows temp paths may use 8.3 short names).
            fail_target = (checksum if fail_checksum else output).resolve()
            with self.subTest(fail_target=fail_target.name):
                def fail_one_publication(src, target):
                    if target == fail_target:
                        raise PermissionError("fixture: publication blocked")
                    return replace(src, target)

                with patch.object(Path, "replace", fail_one_publication):
                    with self.assertRaisesRegex(PermissionError, "publication blocked"):
                        self.pack(name)

                # Check both sides: neither can leave the next packing attempt stuck.
                self.assertFalse(output.exists())
                self.assertFalse(checksum.exists())
                self.assertEqual(self.pack(name), output.resolve())
                self.assertEqual(checksum.read_bytes(), r.checksum_line(output))

    def test_strict_evidence_pack_and_verify(self):
        lock = hashlib.sha256((self.stage / "Cargo.lock").read_bytes()).hexdigest()
        report = {
            "schema_version": 1, "generator": "scripts/audit_dependencies.py",
            "metadata_format_version": 1, "cargo_lock_sha256": lock,
            "counts": {"packages": 1, "lock_packages_absent_from_metadata": 0},
            "packages": [{"name": "fixture"}], "lock_packages_absent_from_metadata": [],
            "evidence_boundaries": {"license_declarations_are_legal_approval": False,
                                    "registry_archives_rehashed": False,
                                    "license_text_completeness_claimed": False},
        }
        path = self.stage / REPORT
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(report), encoding="utf-8")
        (self.stage / "BUILD-INFO.txt").write_text(
            f"Commit: {SHA}\nTarget: x86_64-pc-windows-msvc\n", encoding="utf-8")
        output = self.root / "strict.zip"
        r.pack(self.stage, output, self.data, lock)
        self.assertEqual(r.verify(output, SHA, lock)["source_sha"], SHA)
        self.assertTrue(r.checksum_path(output).is_file())

    def test_strict_pack_failure_does_not_publish(self):
        lock = hashlib.sha256((self.stage / "Cargo.lock").read_bytes()).hexdigest()
        output = self.root / "strict.zip"
        with self.assertRaisesRegex(ValueError, "missing release evidence"):
            r.pack(self.stage, output, self.data, lock)
        self.assertFalse(output.exists())
        self.assertFalse(r.checksum_path(output).exists())


if __name__ == "__main__":
    unittest.main()
