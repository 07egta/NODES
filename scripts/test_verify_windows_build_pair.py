"""Original synthetic paired-artifact fixtures; not runnable executables."""
import hashlib
import io
import json
from pathlib import Path
import struct
import tempfile
from types import SimpleNamespace
import unittest
import zipfile

from verify_windows_build_pair import audit, BINARIES, COMMAND, TARGET, sha

SOURCE = "a" * 40
LOCK = b"version = 4\n\n[[package]]\n"
RUSTC, CARGO = "rustc fixture", "cargo fixture"


def pe(label):
    raw = bytearray(128)
    raw[:2] = b"MZ"
    struct.pack_into("<I", raw, 60, 64)
    raw[64:68] = b"PE\0\0"
    struct.pack_into("<H", raw, 68, 0x8664)
    struct.pack_into("<H", raw, 88, 0x20B)
    return bytes(raw) + label


def zipped(files):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, value in files.items():
            z.writestr(name, value)
    return out.getvalue()


class PairTests(unittest.TestCase):
    def fixture(self, *, stale=False, split=False, lock=LOCK, build=COMMAND,
                sidecar=None, manifest_version="0.1.0"):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        fresh = {name: pe(name.encode()) for name in BINARIES}
        files = dict(fresh)
        if stale:
            files[BINARIES[0]] = pe(b"old")
        files["Cargo.lock"] = lock
        files["BUILD-INFO.txt"] = (f"Commit: {SOURCE}\nTarget: {TARGET}\n"
                                   f"Compiler: {RUSTC}\nBuild: {build}\n").encode()
        manifest = {"schema": 1, "product": "NODES", "channel": "development",
                    "source_sha": SOURCE, "target": TARGET, "version": manifest_version,
                    "rustc": RUSTC, "cargo": CARGO,
                    "files": {n: {"bytes": len(v), "sha256": sha(v)} for n, v in files.items()}}
        inner = zipped({**files, "BUILD-MANIFEST.json": json.dumps(manifest).encode()})
        outer = zipped({"NODES3D-windows.zip": inner, "NODES3D-windows.zip.sha256":
                        sidecar if sidecar is not None else f"{sha(inner)}  NODES3D-windows.zip\n".encode()})
        if split:
            files[BINARIES[1]] = pe(b"other build")
        expanded = zipped(files)
        (root / "outer.zip").write_bytes(outer)
        (root / "expanded.zip").write_bytes(expanded)
        return SimpleNamespace(packaged=root / "outer.zip", expanded=root / "expanded.zip",
                               packaged_digest=sha(outer), expanded_digest=sha(expanded),
                               source=SOURCE, version="0.1.0", rustc=RUSTC, cargo=CARGO,
                               lock_blob=hashlib.sha1(f"blob {len(LOCK)}\0".encode() + LOCK).hexdigest(),
                               audit_only=False, allow_crlf_lock=False,
                               built_exe=sha(fresh[BINARIES[0]]), built_cli=sha(fresh[BINARIES[1]]))

    def test_positive_reference(self):
        self.assertEqual(audit(self.fixture())["status"], "REFERENCE_MATCH")

    def test_relabeled_pair_cannot_pass_reference_gate(self):
        args = self.fixture(stale=True)
        with self.assertRaisesRegex(ValueError, "independent build digest"):
            audit(args)
        args.audit_only, args.built_exe, args.built_cli = True, None, None
        self.assertEqual(audit(args)["status"], "PAIR_ONLY")
        self.assertFalse(audit(args)["release_approved"])

    def test_split_pair(self):
        with self.assertRaisesRegex(ValueError, "paired artifact"):
            audit(self.fixture(split=True))

    def test_external_expectations(self):
        for field, value, error in (("source", "b" * 40, "source_sha"),
                                    ("version", "0.2.0", "version"),
                                    ("rustc", "wrong", "rustc"), ("cargo", "wrong", "cargo"),
                                    ("packaged_digest", "0" * 64, "outer artifact"),
                                    ("built_cli", None, "both independent")):
            with self.subTest(field=field):
                args = self.fixture()
                setattr(args, field, value)
                with self.assertRaisesRegex(ValueError, error):
                    audit(args)

    def test_sidecar_and_command(self):
        for args, error in ((self.fixture(sidecar=b"wrong"), "checksum"),
                            (self.fixture(build="cargo build"), "BUILD-INFO Build")):
            with self.assertRaisesRegex(ValueError, error):
                audit(args)

    def test_uniform_crlf_only_when_explicit(self):
        args = self.fixture(lock=LOCK.replace(b"\n", b"\r\n"))
        with self.assertRaisesRegex(ValueError, "Git blob"):
            audit(args)
        args.allow_crlf_lock = True
        self.assertEqual(audit(args)["lock_comparison"], "CRLF-to-LF")
        args = self.fixture(lock=LOCK.replace(b"\n", b"\r\n", 1))
        args.allow_crlf_lock = True
        with self.assertRaisesRegex(ValueError, "mixed lock"):
            audit(args)


if __name__ == "__main__":
    unittest.main()
