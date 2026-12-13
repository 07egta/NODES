#!/usr/bin/env python3
"""Black-box smoke test of the Python example with a real nodes-cli executable."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def run(cli, output):
    demo = Path(__file__).resolve().parents[1] / "examples/interop/python_cli_demo.py"
    return subprocess.run([sys.executable, "-B", str(demo), "--cli", str(cli),
                           "--output-dir", str(output)], capture_output=True,
                          timeout=330, check=False)


def snapshot(directory):
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
            for p in directory.iterdir() if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    args = parser.parse_args()
    try:
        cli = args.cli.resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix="nodes-python-") as temporary:
            root = Path(temporary)
            output = root / "\u65e5\u672c\u8a9e path with spaces"
            passed = run(cli, output)
            require(passed.returncode == 0, f"real smoke failed: {passed.stderr!r}")
            report = json.loads((output / "report.json").read_text(encoding="utf-8"))
            require(report == json.loads(passed.stdout.decode("utf-8")), "report mismatch")
            require(report["ok"] is True and report["source_revision_verified_by_script"] is False,
                    "unexpected success or source attribution")
            with cli.open("rb") as stream:
                require(report["cli_sha256"] == hashlib.file_digest(stream, "sha256").hexdigest(),
                        "binary digest mismatch")
            observed = report["observed"]
            for stage, volume in (("before", 2400), ("after", 3600)):
                require(observed[stage]["triangles"] == 12 and
                        abs(observed[stage]["signed_volume_mm3"] - volume) <= 1e-5,
                        f"{stage}: wrong shape")
            require(observed["rejected_edit_preserved_files"] is True, "negative edit not checked")
            original = snapshot(output)
            require({"original.morph", "edited.morph", "before.stl", "after.stl", "report.json"}
                    <= original.keys(), "missing output artifacts")
            reused = run(cli, output)
            require(reused.returncode == 1 and snapshot(output) == original,
                    "existing output directory was not preserved")
            missing = run(root / "missing-cli.exe", root / "must-not-exist")
            require(missing.returncode == 1 and not (root / "must-not-exist").exists(),
                    "missing CLI was not rejected")
        print("PASS: real CLI workflow, reused directory rejection, missing executable rejection")
        return 0
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, subprocess.TimeoutExpired) as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
