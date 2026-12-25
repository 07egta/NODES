import copy
import hashlib
import json
import ntpath
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import audit as a

OLD, NEW = "a" * 40, "b" * 40
LOCAL = r"C:\Users\日本 語\AppData\Local"
PROGRAMS = r"C:\Users\日本 語\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"
PROJECT = a.norm(r"C:\Users\日本 語\Documents\作品 1.morph")


def fingerprint(text):
    return {"sha256": hashlib.sha256(text.encode()).hexdigest(), "bytes": len(text.encode())}


def slot(source):
    build = source[:12]
    # The old build is from before the rename to NODES3D, the new one from after it.
    brand = "NODES" if source == OLD else "NODES3D"
    root = ntpath.join(LOCAL, "Programs", "NODES", build)
    return {"source": source, "build_id": build, "version": None,
            "manifest": fingerprint(source), "exe": fingerprint(build),
            "link": ntpath.join(PROGRAMS, f"{brand} ({build}).lnk"),
            "shortcut": {"target": ntpath.join(root, f"{brand}.exe"), "arguments": "",
                         "working_directory": root, "icon": ntpath.join(root, f"{brand}.ico") + ",0"}}


def stages():
    identity = a.sources(OLD, NEW)
    assets = {a.norm(ntpath.join(LOCAL, "NODES", n)): fingerprint(n) for n in a.SETTINGS}
    assets[PROJECT] = fingerprint("actual fixture bytes")
    return [copy.deepcopy({"schema": 1, "phase": phase, "sources": identity, "local": LOCAL,
                           "programs": PROGRAMS, "projects": [PROJECT], "assets": assets,
                           "slots": {r: slot(s) if r in a.PHASES[phase] else None
                                     for r, s in identity.items()}}) for phase in a.PHASES]


class Comparison(unittest.TestCase):
    def test_positive_and_unverified_versions(self):
        result = a.compare(*stages())
        self.assertEqual(result["result"], "PASS")
        self.assertEqual(result["asset_count"], 3)
        self.assertEqual(result["distinct_declared_product_versions"], "NOT_VERIFIED")
        self.assertEqual(result["interactive_gui"], "NOT_VERIFIED")

    def test_declared_versions(self):
        snapshots = stages()
        for snap in snapshots:
            for role, record in snap["slots"].items():
                if record:
                    record["version"] = {"old": "0.1.0", "new": "0.2.0"}[role]
        self.assertEqual(a.compare(*snapshots)["distinct_declared_product_versions"], "PASS")

    def test_project_or_setting_changed_or_lost(self):
        for key in stages()[0]["assets"]:
            for i in (1, 2):
                for remove in (False, True):
                    with self.subTest(key=key, phase=i, remove=remove):
                        snapshots = stages()
                        if remove:
                            del snapshots[i]["assets"][key]
                        else:
                            snapshots[i]["assets"][key] = fingerprint("reset")
                        with self.assertRaises(ValueError):
                            a.compare(*snapshots)

    def test_stale_shortcut_target(self):
        snapshots = stages()
        snapshots[2]["slots"]["new"]["shortcut"]["target"] = slot(OLD)["shortcut"]["target"]
        with self.assertRaisesRegex(ValueError, "shortcut target"):
            a.compare(*snapshots)

    def test_missing_old_or_new_shortcut_record(self):
        for i, role in ((1, "old"), (1, "new"), (2, "new")):
            with self.subTest(i=i, role=role):
                snapshots = stages()
                snapshots[i]["slots"][role] = None
                with self.assertRaises(ValueError):
                    a.compare(*snapshots)

    def test_wrong_shortcut_arguments(self):
        snapshots = stages()
        snapshots[1]["slots"]["new"]["shortcut"]["arguments"] = "--reset-settings"
        with self.assertRaisesRegex(ValueError, "shortcut target"):
            a.compare(*snapshots)

    def test_changed_binary_or_shortcut_metadata(self):
        for role, i in (("old", 1), ("new", 2)):
            for field in ("exe", "manifest", "shortcut"):
                with self.subTest(role=role, field=field):
                    snapshots = stages()
                    record = snapshots[i]["slots"][role]
                    if field == "shortcut":
                        record[field]["working_directory"] = r"C:\Other"
                    else:
                        record[field] = fingerprint("changed")
                    with self.assertRaisesRegex(ValueError, "changed"):
                        a.compare(*snapshots)

    def test_same_source_or_same_prefix(self):
        for new in (OLD, OLD[:12] + "c" * 28):
            with self.assertRaises(ValueError):
                a.sources(OLD, new)

    def test_wrong_profile_and_wrong_phase(self):
        snapshots = stages()
        snapshots[1]["phase"] = "old"
        with self.assertRaises(ValueError):
            a.compare(*snapshots)
        snapshots = stages()
        snapshots[2]["programs"] = r"C:\Different"
        with self.assertRaises(ValueError):
            a.compare(*snapshots)

    def test_old_slot_left_after_removal(self):
        snapshots = stages()
        snapshots[2]["slots"]["old"] = slot(OLD)
        with self.assertRaisesRegex(ValueError, "absent"):
            a.compare(*snapshots)

    def test_digest_binary_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "日本 語.morph"
            p.write_bytes(b"\0\r\n\xff")
            self.assertEqual(a.digest(p), {"bytes": 4, "sha256": hashlib.sha256(p.read_bytes()).hexdigest()})
            p.unlink()
            with self.assertRaises(ValueError):
                a.digest(p)

    @unittest.skipUnless(os.name == "nt", "Windows COM shortcut readback")
    def test_real_lnk_capture(self):
        # Temporary files only; no real install, registry or Start Menu mutation.
        with tempfile.TemporaryDirectory(prefix="NODES 日本 ") as tmp:
            root = Path(tmp) / "slots"
            programs = Path(tmp) / "links"
            folder = root / OLD[:12]
            folder.mkdir(parents=True)
            programs.mkdir()
            exe = folder / "NODES.exe"
            exe.write_bytes(b"synthetic executable; never launched")
            manifest = {"source": OLD, "build_id": OLD[:12],
                        "files": [{"path": "NODES.exe", **a.digest(exe)}]}
            (folder / "MANIFEST.json").write_text(json.dumps(manifest), encoding="utf-8")
            link = programs / f"NODES ({OLD[:12]}).lnk"
            ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
            env = dict(os.environ, QA_LINK=str(link), QA_TARGET=str(exe), QA_DIR=str(folder))
            subprocess.run([str(ps), "-NoProfile", "-NonInteractive", "-Command",
                            "$ErrorActionPreference='Stop'; "
                            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:QA_LINK);"
                            "$s.TargetPath=$env:QA_TARGET;$s.WorkingDirectory=$env:QA_DIR;$s.Save()"],
                           env=env, check=True, timeout=30)
            self.assertTrue(a.same(a.record_slot(root, programs, OLD, True)["shortcut"]["target"], str(exe)))
            with self.assertRaises(ValueError):
                a.record_slot(root, programs, OLD, False)
            exe.write_bytes(b"corrupted")
            with self.assertRaisesRegex(ValueError, "does not match"):
                a.record_slot(root, programs, OLD, True)


if __name__ == "__main__":
    unittest.main()
