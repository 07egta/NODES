import copy
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import smoke


def evaluated(a=7, b=5):
    def node(i, kind, value):
        return {"node_id": i, "kind": kind, "disabled": False,
                "data": {"item_count": 1, "branch_count": 1, "preview_truncated": False,
                         "preview": [{"kind": "number", "value": value}]}}
    return {"project": {"node_count": 3}, "evaluation": {"cancelled": False,
            "nodes": [node(0, "number", a), node(1, "number", b), node(2, "add", a+b)]}}


class Tests(unittest.TestCase):
    def test_oracle_positive(self):
        smoke.oracle(evaluated(), 7, 5)
        smoke.oracle(evaluated(11, 5), 11, 5)

    def test_oracle_negative(self):
        for field in ("sum", "disabled", "cancelled", "duplicate", "empty", "bool"):
            with self.subTest(field=field):
                e = copy.deepcopy(evaluated())
                nodes = e["evaluation"]["nodes"]
                if field == "sum":
                    nodes[2]["data"]["preview"][0]["value"] = 13
                elif field == "disabled":
                    nodes[2]["disabled"] = True
                elif field == "cancelled":
                    e["evaluation"]["cancelled"] = True
                elif field == "duplicate":
                    nodes[2]["node_id"] = 1
                elif field == "empty":
                    nodes[2]["data"]["preview"] = []
                else:
                    nodes[0]["data"]["preview"][0]["value"] = True
                with self.assertRaises(RuntimeError):
                    smoke.oracle(e, 7, 5)

    def test_archive_identity_both_formats(self):
        for static in (False, True):
            with self.subTest(static=static), tempfile.TemporaryDirectory() as td:
                root = Path(td)
                pkg = root / "pkg"
                pkg.mkdir()
                records = {}
                for n in smoke.EXES:
                    f = pkg / n
                    f.write_bytes(n.encode())
                    records[n] = {"bytes": f.stat().st_size, "sha256": smoke.sha(f)}
                name = "MANIFEST.json" if static else "BUILD-MANIFEST.json"
                m = ({"source": "a"*40, "files": [dict(path=k, **v) for k,v in records.items()]}
                     if static else {"source_sha": "a"*40, "files": records})
                (pkg / name).write_text(json.dumps(m), encoding="utf-8")
                archive = root / "candidate.zip"
                with zipfile.ZipFile(archive, "w") as z:
                    for f in pkg.iterdir():
                        z.write(f, f.name)
                h = smoke.sha(archive)
                self.assertEqual(smoke.identity(archive, pkg, h, "a"*40)["source_sha"], "a"*40)
                with self.assertRaisesRegex(RuntimeError, "archive SHA"):
                    smoke.identity(archive, pkg, "0"*64, "a"*40)
                with self.assertRaisesRegex(RuntimeError, "source SHA"):
                    smoke.identity(archive, pkg, h, "b"*40)
                (pkg / smoke.EXES[0]).write_bytes(b"x"*records[smoke.EXES[0]]["bytes"])
                with self.assertRaisesRegex(RuntimeError, "exe hash"):
                    smoke.identity(archive, pkg, h, "a"*40)

    def test_request(self):
        edits = smoke.request()["edits"]
        self.assertEqual([e["input"] for e in edits if e["op"] == "connect"], ["a", "b"])
        self.assertEqual([e["value"] for e in edits if e["op"] == "set"], [7, 5])


if __name__ == "__main__":
    unittest.main()
