#!/usr/bin/env python3
"""Build/CI only: stage agent from the same Cargo build and smoke extracted binaries."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import time


def executable(name):
    return name + (".exe" if platform.system() == "Windows" else "")


def agent_target(metadata):
    data = json.loads(metadata.read_text(encoding="utf-8-sig"))
    roots = [p for p in data["packages"] if p["name"] == "nodes"
             and p["id"] in data["workspace_members"]]
    if len(roots) != 1:
        raise ValueError("cannot identify unique NODES workspace package")
    return any(t["name"] == "nodes-agent" and "bin" in t["kind"]
               for t in roots[0]["targets"])


def stage_agent(metadata, binaries, package):
    expected = agent_target(metadata)
    name = executable("nodes-agent")
    target = package / name
    if target.exists():
        raise ValueError("refuse a pre-existing staged agent")
    if expected:
        shutil.copy2(binaries / name, target)
    print("nodes-agent: " + ("included" if expected else "not integrated in source"))
    return expected


def run(binary, args, cwd, input_bytes=None):
    start = time.monotonic()
    result = subprocess.run([str(binary), *args], cwd=cwd, input=input_bytes,
                            stdin=subprocess.DEVNULL if input_bytes is None else None,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=40, check=False)
    if result.returncode:
        raise RuntimeError(f"{binary.name} exit {result.returncode}: "
                           f"{result.stderr[-2000:].decode(errors='replace')}")
    return result.stdout, round((time.monotonic() - start) * 1000, 2)


def smoke(package, expected):
    package = package.resolve(strict=True)
    names = ["NODES", "nodes-cli"] + (["nodes-agent"] if expected else [])
    if (package / executable("nodes-agent")).exists() != expected:
        raise ValueError("agent inventory disagrees with source/manifest")
    report = {"platform": platform.system(), "architecture": platform.machine(),
              "agent_expected": expected, "gui_interactive_verified": False,
              "external_ai_verified": False, "files": {}}
    for name in names:
        path = package / executable(name)
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"missing or unsafe executable: {path}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        report["files"][name] = {"path": str(path), "bytes": path.stat().st_size,
                                 "sha256": digest}
    gui, gui_ms = run(package / executable("NODES"), ["--node-catalog"], package)
    cli, cli_ms = run(package / executable("nodes-cli"), ["catalog"], package)
    # The GUI entrypoint and CLI must enumerate the same catalog.
    gui_data, cli_data = json.loads(gui), json.loads(cli)
    if not gui_data or cli_data.get("ok") is not True or gui_data != cli_data.get("result", {}).get("catalog"):
        raise ValueError("GUI/CLI catalog mismatch")
    report["files"]["NODES"]["headless_catalog_ms"] = gui_ms
    report["files"]["nodes-cli"]["catalog_ms"] = cli_ms
    if expected:
        # Read-only, empty session; EOF must terminate. Transport conformance
        # and external client integration are owned by the MCP implementation.
        output, agent_ms = run(package / executable("nodes-agent"), ["--empty"],
                               package, b"")
        if output.strip():
            raise ValueError("unexpected stdout on agent startup/EOF")
        report["files"]["nodes-agent"]["empty_start_exit_ms"] = agent_ms
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    stage = sub.add_parser("stage-agent")
    stage.add_argument("--metadata", type=Path, required=True)
    stage.add_argument("--binaries", type=Path, required=True)
    stage.add_argument("--package", type=Path, required=True)
    check = sub.add_parser("smoke")
    source = check.add_mutually_exclusive_group(required=True)
    source.add_argument("--metadata", type=Path)
    source.add_argument("--manifest", type=Path)
    check.add_argument("--package", type=Path, required=True)
    check.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "stage-agent":
        stage_agent(args.metadata, args.binaries, args.package)
        return
    expected = (agent_target(args.metadata) if args.metadata else
                json.loads(args.manifest.read_text(encoding="utf-8-sig"))["agent_available"])
    if type(expected) is not bool:
        raise ValueError("invalid agent availability")
    report = smoke(args.package, expected)
    args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n",
                           encoding="utf-8")


if __name__ == "__main__":
    main()
