#!/usr/bin/env python3
"""Independent schema-2 Windows portable ZIP audit for #1116 (developer only).

Pass the trusted ZIP SHA, build checkout SHA and Cargo package version explicitly.
Without --launch, only inspect archive bytes (never execute them). Exit 0 = all
requested checks passed; 1 = invalid archive/probe; 2 = agent absent or launch not
performed. Launch requires native Windows and does not install or edit settings.
CLI cli_version is a protocol number, not Cargo's package version.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import queue
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import unittest
import zipfile

AGENT = "nodes-agent.exe"
MAX_FRAME = 1024 * 1024
MAX_TOTAL = 2 * 1024**3


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(stream):
    return hashlib.file_digest(stream, "sha256").hexdigest()


def unique_json(data):
    def pairs(items):
        result = {}
        for key, value in items:
            require(key not in result, f"duplicate JSON key: {key}")
            result[key] = value
        return result
    return json.loads(data, object_pairs_hook=pairs)


def safe_name(name):
    p = PurePosixPath(name)
    require(name and p.parts and p.as_posix() == name and not p.is_absolute(), f"unsafe path: {name}")
    for part in p.parts:
        require(part not in (".", "..") and not part.endswith((" ", "."))
                and not re.search(r'[<>:"\\|?*\x00-\x1f]', part)
                and not re.fullmatch(r"CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[1-9\u00b9\u00b2\u00b3]",
                                     part.split(".", 1)[0].rstrip(" "), re.I),
                f"unsafe Windows path: {name}")
    return name


def inspect(z, source, version):
    infos = {}
    folded = set()
    total = 0
    for item in z.infolist():
        name = safe_name(item.filename)
        require(not item.is_dir() and not stat.S_ISLNK(item.external_attr >> 16),
                f"non-regular entry: {name}")
        require(name.casefold() not in folded, f"duplicate path: {name}")
        folded.add(name.casefold())
        infos[name] = item
        total += item.file_size
        require(total <= MAX_TOTAL and len(infos) <= 10000, "ZIP size/count limit")
    require("MANIFEST.json" in infos and infos["MANIFEST.json"].file_size <= 4*MAX_FRAME,
            "missing or oversized manifest")
    m = unique_json(z.read("MANIFEST.json"))
    require(m["schema"] == 2 and m["target"] == "x86_64-pc-windows-msvc", "wrong schema/target")
    require(m["source"] == source and m["version"] == version, "source/version mismatch")
    require(type(m["agent_available"]) is bool, "invalid agent availability")
    records = {}
    for row in m["files"]:
        name = safe_name(row["path"])
        require(name not in records, f"duplicate manifest entry: {name}")
        records[name] = row
    require(set(records) == set(infos) - {"MANIFEST.json"}, "manifest/ZIP inventory mismatch")
    for name, row in records.items():
        require(type(row["bytes"]) is int and row["bytes"] == infos[name].file_size,
                f"size mismatch: {name}")
        with z.open(name) as stream:
            require(digest(stream) == row["sha256"], f"hash mismatch: {name}")
    require({"NODES.exe", "nodes-cli.exe"} <= records.keys(), "missing GUI/CLI")
    candidates = [n for n in records if PurePosixPath(n).name.casefold() == AGENT]
    expected = [AGENT] if m["agent_available"] else []
    require(candidates == expected, "agent detection: missing, unexpected, nested or wrong-case executable")
    require(not expected or records[AGENT]["bytes"] > 0, "empty agent executable")
    return {"source": source, "version": version, "manifest_files": len(records),
            "manifest_hashes_verified": True, "agent_present": bool(candidates),
            "agent_sha256": records[AGENT]["sha256"] if candidates else None}


def read_version(command, version, env):
    # Only the existing initialize response is used; transport conformance is out of scope.
    frames = queue.Queue(maxsize=2)
    with tempfile.TemporaryFile() as err:
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=err, env=env, shell=False) as p:
            def reader():
                for _ in range(2):
                    line = p.stdout.readline(MAX_FRAME + 1)
                    frames.put(line)
                    if not line or len(line) > MAX_FRAME:
                        break
            thread = threading.Thread(target=reader, daemon=True)
            thread.start()
            try:
                req = {"jsonrpc": "2.0", "id": "package-version", "method": "initialize",
                       "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                                  "clientInfo": {"name": "package-audit", "version": "1"}}}
                p.stdin.write(json.dumps(req).encode() + b"\n")
                p.stdin.flush()
                line = frames.get(timeout=15)
                require(line.endswith(b"\n") and len(line) <= MAX_FRAME, "invalid initialize frame")
                reply = unique_json(line)
                require(reply["jsonrpc"] == "2.0" and reply["id"] == req["id"]
                        and "error" not in reply, "invalid initialize response")
                result = reply["result"]
                require(result["protocolVersion"] == "2025-11-25", "unexpected protocol version")
                info = result["serverInfo"]
                require(info["name"] == "nodes-agent" and info["version"] == version,
                        f"agent serverInfo mismatch: {info!r}")
                p.stdin.close()
                require(p.wait(timeout=10) == 0, "agent EOF exit failed")
                require(frames.get(timeout=5) == b"", "unexpected agent stdout")
                return info["version"]
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()
                thread.join(timeout=2)


def launch(z, version):
    require(os.name == "nt", "native Windows required for Windows executable launch")
    root = Path(os.environ["SystemRoot"])
    require(root.is_absolute() and (root / "System32").is_dir(), "invalid SystemRoot")
    env = dict(os.environ, PATH=os.pathsep.join((str(root / "System32"), str(root))))
    with tempfile.TemporaryDirectory(prefix="nodes audit ") as d:
        parent = Path(d).resolve()
        package = parent / "NODES \u65e5\u672c package"
        outside = parent / "other cwd"
        package.mkdir()
        outside.mkdir()
        for item in z.infolist():
            target = package / item.filename
            target.parent.mkdir(parents=True, exist_ok=True)
            with z.open(item) as src, target.open("xb") as dst:
                shutil.copyfileobj(src, dst)
        binary = package / AGENT
        old = Path.cwd()
        results = {}
        try:
            # On Windows cwd= alone does not reliably resolve a relative executable.
            # Set the actual parent process CWD, single-threaded, and use explicit paths.
            for label, cwd, path in (("absolute_outside", outside, str(binary)),
                                     ("relative_inside", package, ".\\" + AGENT),
                                     ("relative_outside", outside, os.path.relpath(binary, outside))):
                os.chdir(cwd)
                results[label] = read_version([path, "--empty"], version, env)
        finally:
            os.chdir(old)
        return results


def audit(path, source, version, sha, run=False):
    require(re.fullmatch(r"[0-9a-f]{40}", source) and re.fullmatch(r"[0-9a-f]{64}", sha),
            "expected full lowercase source/ZIP SHA")
    with path.open("rb") as stream:
        require(digest(stream) == sha, "ZIP SHA256 mismatch")
        stream.seek(0)
        with zipfile.ZipFile(stream) as z:
            report = inspect(z, source, version)
            report["zip_sha256"] = sha
            report["launch"] = None
            if report["agent_present"] and run:
                report["launch"] = launch(z, version)
            report["status"] = ("PASS" if report["launch"] else
                                "BLOCKED_NO_AGENT" if not report["agent_present"] else "INVENTORY_ONLY")
            return report


class FixtureTests(unittest.TestCase):
    def test_inventory(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "fixture.zip"
            for mode in ("present", "absent", "missing", "nested", "wrong-case", "extra", "tamper", "version", "source", "duplicate"):
                with self.subTest(mode=mode):
                    files = {"NODES.exe": b"gui", "nodes-cli.exe": b"cli"}
                    if mode in ("present", "extra", "tamper", "version", "source", "duplicate"):
                        files[AGENT] = b"agent"
                    elif mode == "nested":
                        files["bin/" + AGENT] = b"agent"
                    elif mode == "wrong-case":
                        files[AGENT.upper()] = b"agent"
                    m = {"schema": 2, "target": "x86_64-pc-windows-msvc", "source": "a"*40,
                         "version": "0.1.0", "agent_available": mode not in ("absent", "extra"),
                         "files": [{"path": n, "bytes": len(b), "sha256": hashlib.sha256(b).hexdigest()}
                                   for n, b in files.items()]}
                    if mode == "tamper":
                        files[AGENT] = b"wrong"
                    if mode == "version":
                        m["version"] = "0.0.1"
                    if mode == "source":
                        m["source"] = "b"*40
                    with zipfile.ZipFile(p, "w") as z:
                        for name, data in files.items():
                            z.writestr(name, data)
                        if mode == "duplicate":
                            z.writestr(AGENT.upper(), b"agent")
                        z.writestr("MANIFEST.json", json.dumps(m))
                    with p.open("rb") as stream:
                        sha = digest(stream)
                    if mode in ("present", "absent"):
                        r = audit(p, "a"*40, "0.1.0", sha)
                        self.assertEqual(r["status"], "INVENTORY_ONLY" if mode == "present" else "BLOCKED_NO_AGENT")
                        with self.assertRaises(ValueError):
                            audit(p, "a"*40, "0.1.0", "0"*64)
                    else:
                        with self.assertRaises(ValueError):
                            audit(p, "a"*40, "0.1.0", sha)

    def test_version_probe(self):
        fake = ('import json,sys; r=json.loads(sys.stdin.readline()); '
                'print(json.dumps({"jsonrpc":"2.0","id":r["id"],"result":'
                '{"protocolVersion":"2025-11-25","serverInfo":{"name":"nodes-agent",'
                '"version":sys.argv[1]}}}),flush=True); sys.stdin.read()')
        self.assertEqual(read_version([sys.executable, "-c", fake, "0.1.0"], "0.1.0", None), "0.1.0")
        with self.assertRaises(ValueError):
            read_version([sys.executable, "-c", fake, "0.0.1"], "0.1.0", None)

    def test_unsafe_names(self):
        for name in ("../nodes-agent.exe", "a/../b", "C:/b", "a\\b", "a//b", "CON", "COM1.txt", "LPT\u00b2", ".", "a.", "a:stream"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                safe_name(name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--zip", type=Path)
    parser.add_argument("--source")
    parser.add_argument("--version")
    parser.add_argument("--sha256")
    parser.add_argument("--launch", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromTestCase(FixtureTests)).wasSuccessful() else 1
    if not all((args.zip, args.source, args.version, args.sha256)):
        parser.error("--zip, --source, --version and --sha256 are required")
    try:
        report = audit(args.zip, args.source, args.version, args.sha256, args.launch)
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return 0 if report["status"] == "PASS" else 2
    except (OSError, ValueError, KeyError, TypeError, AttributeError, RuntimeError, queue.Empty,
            subprocess.SubprocessError, zipfile.BadZipFile) as exc:
        print(json.dumps({"status": "FAIL", "error": str(exc) or type(exc).__name__}), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
