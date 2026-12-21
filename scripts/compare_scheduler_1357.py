"""Paired same-host release evidence, never a timing threshold or power claim."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile

FIXTURE = Path("tests/scheduler_latency_1357.rs")
TEST = "scheduler_latency_1357"


def output(command, cwd):
    return subprocess.check_output(command, cwd=cwd, text=True).strip()


def build(root, target, binary):
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    command = [
        "cargo", "test", "--release", "--locked", "--test", TEST,
        "--no-run", "--message-format=json",
    ]
    executable = None
    with subprocess.Popen(
        command, cwd=root, env=env, stdout=subprocess.PIPE,
        text=True, encoding="utf-8", errors="replace",
    ) as process:
        for line in process.stdout:
            try:
                message = json.loads(line)
            except ValueError:
                print(line, end="")
                continue
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered") or "", end="")
            if (message.get("reason") == "compiler-artifact"
                    and message.get("target", {}).get("name") == TEST
                    and message.get("executable")):
                executable = Path(message["executable"])
        if process.wait() != 0:
            raise RuntimeError(f"Build failed: {root}")
    if executable is None:
        raise RuntimeError("Test executable not found")
    shutil.copy2(executable, binary)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--base-sha", required=True)
    parser.add_argument("--head-sha", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    baseline, candidate = args.baseline.resolve(), args.candidate.resolve()
    evidence = args.output.resolve()
    evidence.mkdir(parents=True, exist_ok=True)
    for root, sha in [(baseline, args.base_sha), (candidate, args.head_sha)]:
        actual = output(["git", "rev-parse", "HEAD"], root)
        if actual != sha:
            raise RuntimeError(f"Expected {sha}, got {actual}")
    fixture = (candidate / FIXTURE).read_bytes()
    baseline_fixture = baseline / FIXTURE
    if baseline_fixture.exists() and baseline_fixture.read_bytes() != fixture:
        raise RuntimeError("Conflicting baseline fixture")
    baseline_fixture.write_bytes(fixture)
    metadata = {
        "baseline_sha": args.base_sha,
        "candidate_sha": args.head_sha,
        "fixture_sha256": hashlib.sha256(fixture).hexdigest(),
        "os": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "logical_cpu_count": os.cpu_count(),
        "rustc": output(["rustc", "--version", "--verbose"], candidate),
        "cargo": output(["cargo", "--version"], candidate),
        "profile": "release",
        "order": ["baseline", "candidate", "candidate", "baseline"],
        "power_energy_temperature": None,
        "physical_gui_latency": None,
        "peak_rss": "Linux /usr/bin/time -v whole process; unavailable otherwise",
        "status": "running",
    }
    report = evidence / "environment.json"
    report.write_text(json.dumps(metadata, indent=2), encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="nodes-scheduler-") as tmp:
        temp = Path(tmp)
        suffix = ".exe" if os.name == "nt" else ""
        binaries = {}
        for label, root in [("baseline", baseline), ("candidate", candidate)]:
            binary = temp / (label + suffix)
            build(root, temp / "target", binary)
            binaries[label] = binary
        for index, label in enumerate(metadata["order"], start=1):
            command = [
                str(binaries[label]), "--ignored", "--exact",
                "scheduler_release_matrix", "--nocapture", "--test-threads=1",
            ]
            if platform.system() == "Linux" and Path("/usr/bin/time").is_file():
                command = ["/usr/bin/time", "-v", *command]
            log = evidence / f"{index}-{label}.log"
            with log.open("w", encoding="utf-8") as stream:
                subprocess.run(command, cwd=candidate, stdout=stream,
                               stderr=subprocess.STDOUT, check=True)
            text = log.read_text(encoding="utf-8", errors="replace")
            rows = [line for line in text.splitlines()
                    if "scheduler1357 workload=" in line]
            if len(rows) != 32 or any("parity=exact" not in row for row in rows):
                raise RuntimeError(f"Incomplete fixture evidence: {log}")
            print(f"{label}: {len(rows)} exact parity rows; {log}")
    metadata["status"] = "complete"
    report.write_text(json.dumps(metadata, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
