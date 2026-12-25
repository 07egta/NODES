"""Independent pre-staging Windows build receipt / ZIP origin check (developer only)."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
import zipfile

TARGET = "x86_64-pc-windows-msvc"
TOOLCHAIN = "1.100.0"
BINARIES = ("NODES3D.exe", "nodes-cli.exe")
FLAGS = "-C target-feature=+crt-static"
LIMIT = 2 * 1024**3


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(root, *args, env=None):
    return subprocess.check_output(args, cwd=root, env=env)


def digest(stream):
    h = hashlib.sha256()
    size = 0
    while chunk := stream.read(1024**2):
        size += len(chunk)
        require(size <= LIMIT, "file too large")
        h.update(chunk)
    return {"sha256": h.hexdigest(), "bytes": size}


def file_digest(path):
    with path.open("rb") as stream:
        return digest(stream)


def source(root, sha):
    require(re.fullmatch(r"[0-9a-f]{40}", sha), "full lowercase source SHA required")
    require(run(root, "git", "rev-parse", "HEAD").decode().strip() == sha,
            "checkout SHA mismatch")
    require(not run(root, "git", "status", "--porcelain", "--untracked-files=all"),
            "checkout must be clean")
    raw = run(root, "git", "show", f"{sha}:Cargo.toml")
    lock = run(root, "git", "show", f"{sha}:Cargo.lock")
    package = tomllib.loads(raw.decode())["package"]
    require(package["name"] == "nodes", "wrong Cargo package")
    return {"source": sha, "version": package["version"],
            "cargo_toml_sha256": hashlib.sha256(raw).hexdigest(),
            "cargo_lock_sha256": hashlib.sha256(lock).hexdigest()}


def recipe(flavor):
    return {"target": TARGET, "toolchain": TOOLCHAIN, "profile": "release",
            "locked": True, "bins": True, "crt": flavor,
            "rustflags": FLAGS if flavor == "static" else ""}


def build(root, sha, flavor, output):
    require(os.name == "nt", "fresh native Windows build required")
    meta = source(root, sha)
    require(not output.is_relative_to(root), "output must be outside checkout")
    # Reject common ambient Cargo overrides instead of silently mislabeling them.
    env = os.environ.copy()
    for key in env:
        upper = key.upper()
        require(not (upper.startswith(("CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_BUILD_"))
                    or upper in {"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC",
                                 "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"}),
                f"unset build override: {key}")
    if flavor == "static":
        env["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"] = FLAGS
    output.mkdir(parents=True, exist_ok=False)
    target_dir = output / "target"
    rustc = run(root, "rustc", "+" + TOOLCHAIN, "--version", env=env).decode().strip()
    cargo = run(root, "cargo", "+" + TOOLCHAIN, "--version", env=env).decode().strip()
    require(rustc.startswith("rustc " + TOOLCHAIN + " ") and
            cargo.startswith("cargo " + TOOLCHAIN + " "), "unexpected toolchain")
    command = ["cargo", "+" + TOOLCHAIN, "build", "--release", "--locked", "--bins",
               "--target", TARGET, "--target-dir", str(target_dir)]
    with (output / "build.log").open("xb") as log:
        subprocess.run(command, cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT,
                       check=True)
    require(source(root, sha) == meta, "source changed during build")
    binaries = target_dir / TARGET / "release"
    records = {name: file_digest(binaries / name) for name in BINARIES}
    require(all(r["bytes"] > 0 for r in records.values()), "empty build output")
    receipt = {"schema": 1, **meta, **recipe(flavor), "rustc": rustc,
               "cargo": cargo, "binaries": records}
    (output / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print(f"Recorded fresh binaries: {binaries}")


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def verify(archive, receipt, meta, flavor):
    expected = {"schema": 1, **meta, **recipe(flavor)}
    require(all(receipt.get(k) == v for k, v in expected.items()), "receipt/source/config mismatch")
    require(receipt.get("rustc", "").startswith("rustc " + TOOLCHAIN + " ") and
            receipt.get("cargo", "").startswith("cargo " + TOOLCHAIN + " "), "receipt toolchain mismatch")
    require(set(receipt["binaries"]) == set(BINARIES), "receipt binary inventory mismatch")
    with zipfile.ZipFile(archive) as z:
        names = z.namelist()
        require(len(set(n.casefold() for n in names)) == len(names), "ambiguous ZIP names")
        name = "MANIFEST.json" if flavor == "static" else "BUILD-MANIFEST.json"
        require(z.getinfo(name).file_size <= 8 * 1024**2, "manifest too large")
        manifest = json.loads(z.read(name), object_pairs_hook=unique)
        if flavor == "static":
            require(manifest["source"] == meta["source"] and
                    manifest["build_id"] == meta["source"][:12], "static source/build ID mismatch")
            entries = manifest["files"]
            records = {entry["path"]: {k: entry[k] for k in ("sha256", "bytes")} for entry in entries}
            require(len(records) == len(entries), "duplicate static manifest path")
            # Current static schema omits version/compiler; receipt supplies these.
        else:
            for key, value in {"schema": 1, "product": "NODES", "channel": "development",
                               "source_sha": meta["source"], "version": meta["version"],
                               "target": TARGET, "rustc": receipt["rustc"], "cargo": receipt["cargo"]}.items():
                require(manifest.get(key) == value, f"manifest {key} mismatch")
            records = manifest["files"]
        for filename in (*BINARIES, "Cargo.lock"):
            with z.open(filename) as stream:
                actual = digest(stream)
            require(records[filename] == actual, f"manifest payload mismatch: {filename}")
            if filename in BINARIES:
                require(actual["bytes"] > 0 and actual == receipt["binaries"][filename],
                        f"not the recorded fresh build: {filename}")
            else:
                require(actual["sha256"] == meta["cargo_lock_sha256"], "wrong Cargo.lock")
    return {"status": "MATCH", **expected, "zip_sha256": file_digest(archive)["sha256"],
            "binaries": receipt["binaries"], "rustc": receipt["rustc"], "cargo": receipt["cargo"],
            "static_manifest_version": "absent; from receipt" if flavor == "static" else None}


class Fixtures(unittest.TestCase):
    def test_origin(self):
        import io
        meta = {"source": "a" * 40, "version": "0.1.0", "cargo_toml_sha256": "b" * 64,
                "cargo_lock_sha256": hashlib.sha256(b"lock").hexdigest()}
        payload = {"NODES3D.exe": b"new GUI", "nodes-cli.exe": b"new CLI", "Cargo.lock": b"lock"}
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "candidate.zip"
            for flavor in ("default", "static"):
                receipt = {"schema": 1, **meta, **recipe(flavor), "rustc": "rustc 1.100.0 fixture",
                           "cargo": "cargo 1.100.0 fixture",
                           "binaries": {n: digest(io.BytesIO(payload[n])) for n in BINARIES}}
                for case in ("good", "old-gui", "old-cli", "lock", "sha", "version", "config", "toolchain"):
                    with self.subTest(flavor=flavor, case=case):
                        data = dict(payload)
                        r = dict(receipt)
                        if case == "old-gui": data["NODES3D.exe"] = b"old GUI"
                        if case == "old-cli": data["nodes-cli.exe"] = b"old CLI"
                        if case == "lock": data["Cargo.lock"] = b"old lock"
                        if case == "config": r["profile"] = "debug"
                        if case == "toolchain": r["rustc"] = "rustc 1.99.0 fixture"
                        sha = "c" * 40 if case == "sha" else meta["source"]
                        version = "0.0.1" if case == "version" else meta["version"]
                        records = {n: digest(io.BytesIO(v)) for n, v in data.items()}
                        if flavor == "static":
                            manifest = {"source": sha, "build_id": sha[:12],
                                        "files": [{"path": n, **v} for n, v in records.items()]}
                            name = "MANIFEST.json"
                            if case == "version": r["version"] = version
                        else:
                            manifest = {"schema": 1, "product": "NODES", "channel": "development",
                                        "source_sha": sha, "version": version, "target": TARGET,
                                        "rustc": receipt["rustc"], "cargo": receipt["cargo"], "files": records}
                            name = "BUILD-MANIFEST.json"
                        with zipfile.ZipFile(path, "w") as z:
                            for n, v in data.items(): z.writestr(n, v)
                            z.writestr(name, json.dumps(manifest))
                        if case == "good":
                            self.assertEqual(verify(path, r, meta, flavor)["status"], "MATCH")
                        else:
                            with self.assertRaises(ValueError): verify(path, r, meta, flavor)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", choices=("build", "verify", "self-test"))
    p.add_argument("--checkout", type=Path, default=Path.cwd())
    p.add_argument("--sha")
    p.add_argument("--flavor", choices=("default", "static"), default="default")
    p.add_argument("--output", type=Path)
    p.add_argument("--archive", type=Path)
    p.add_argument("--receipt", type=Path)
    args = p.parse_args()
    if args.mode == "self-test":
        return 0 if unittest.TextTestRunner(verbosity=2).run(
            unittest.defaultTestLoader.loadTestsFromTestCase(Fixtures)).wasSuccessful() else 1
    try:
        require(args.sha, "--sha required")
        root = args.checkout.resolve()
        if args.mode == "build":
            require(args.output, "--output required")
            build(root, args.sha, args.flavor, args.output.resolve())
        else:
            require(args.archive and args.receipt, "--archive and --receipt required")
            receipt = json.loads(args.receipt.read_text(encoding="utf-8"), object_pairs_hook=unique)
            print(json.dumps(verify(args.archive, receipt, source(root, args.sha), args.flavor), indent=2))
        return 0
    except (ValueError, KeyError, TypeError, AttributeError, OSError, subprocess.SubprocessError,
            zipfile.BadZipFile, RuntimeError) as exc:
        print(f"HOLD: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
