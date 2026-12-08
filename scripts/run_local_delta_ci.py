"""Exact-SHA paired release tests. Run on the same runner, without timing builds."""
import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys


def git_sha(path):
    return subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=path, text=True
    ).strip()


def build(path, name, env):
    result = subprocess.run(
        ["cargo", "test", "--locked", "--release", "--no-run", "--test", name,
         "--message-format=json"],
        cwd=path, env=env, text=True, stdout=subprocess.PIPE, check=True,
    )
    matches = []
    for line in result.stdout.splitlines():
        obj = json.loads(line)
        if (obj.get("reason") == "compiler-artifact"
                and obj.get("target", {}).get("name") == name
                and obj.get("executable")):
            matches.append(Path(obj["executable"]).resolve())
    if len(matches) != 1 or not matches[0].is_file():
        raise RuntimeError(f"expected one executable for {name}: {matches}")
    return matches[0]


def run_test(exe, cwd, name, output, args):
    log = output / f"{name}.txt"
    command = [str(exe), *args]
    rss = output / f"{name}-peak-rss-kib.txt"
    if sys.platform.startswith("linux"):
        command = ["/usr/bin/time", "-f", "%M", "-o", str(rss), *command]
    with log.open("w", encoding="utf-8") as stream:
        status = subprocess.run(command, cwd=cwd, stdout=stream,
                                stderr=subprocess.STDOUT, check=False)
    print(log.read_text(encoding="utf-8", errors="replace"))
    if status.returncode:
        raise RuntimeError(f"{name} failed with {status.returncode}")
    if rss.is_file():
        print(f"{name} process peak RSS KiB: {rss.read_text().strip()}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True, type=Path)
    parser.add_argument("--head", required=True, type=Path)
    parser.add_argument("--base-sha", required=True)
    parser.add_argument("--head-sha", required=True)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    base, head, output = (p.resolve() for p in (args.base, args.head, args.output))
    output.mkdir(parents=True, exist_ok=True)
    if git_sha(base) != args.base_sha or git_sha(head) != args.head_sha:
        raise RuntimeError("checkout SHA mismatch")
    metadata = {
        "base_sha": args.base_sha,
        "head_sha": args.head_sha,
        "platform": platform.platform(),
        "cpu_count": os.cpu_count(),
        "rustc": subprocess.check_output(["rustc", "-Vv"], text=True),
        "profile": "release (repository defaults)",
        "peak_rss": "test-process KiB on Linux; unavailable on Windows",
        "note": "base has only the candidate's baseline-compatible test sources copied in",
    }
    (output / "metadata.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
    for rel in ("tests/local_delta_baseline.rs", "tests/local_delta_fixture/mod.rs"):
        dest = base / rel
        if dest.exists():
            raise RuntimeError(f"baseline fixture path already exists: {dest}")
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(head / rel, dest)
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = str(output.parent / "paired-target")
    baseline = build(base, "local_delta_baseline", env)
    ignored = ["--ignored", "--nocapture", "--test-threads=1"]
    run_test(baseline, base, "base-full", output, ignored)
    # Build and run sequentially: target names are identical across checkouts.
    candidate = build(head, "local_delta_baseline", env)
    run_test(candidate, head, "head-full", output, ignored)
    delta = build(head, "local_delta_regressions", env)
    run_test(delta, head, "head-regressions", output, ["--test-threads=1"])
    run_test(delta, head, "head-delta", output, ignored)


if __name__ == "__main__":
    main()
