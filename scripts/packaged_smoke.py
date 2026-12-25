#!/usr/bin/env python3
"""Build/CI only: stage agent from the same Cargo build and smoke extracted binaries."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import queue
import shutil
import subprocess
import sys
import threading
import tempfile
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


def smoke_environment():
    """Windows package probes must not find developer runtimes on PATH."""
    env = os.environ.copy()
    if platform.system() == "Windows":
        root = Path(os.environ["SystemRoot"])
        if not root.is_absolute() or not (root / "System32").is_dir():
            raise ValueError("invalid Windows system directory")
        env["PATH"] = os.pathsep.join((str(root / "System32"), str(root)))
    return env


def run(binary, args, cwd, input_bytes=None, env=None):
    start = time.monotonic()
    result = subprocess.run([str(binary), *args], cwd=cwd, input=input_bytes,
                            stdin=subprocess.DEVNULL if input_bytes is None else None,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=40, check=False, env=env)
    if result.returncode:
        raise RuntimeError(f"{binary.name} exit {result.returncode}: "
                           f"{result.stderr[-2000:].decode(errors='replace')}")
    return result.stdout, round((time.monotonic() - start) * 1000, 2)


def legacy_agent_smoke(command, cwd, env=None):
    """Probe the extracted executable, not a library or a real AI client."""
    start = time.monotonic()
    version = "2025-11-25"
    limit = 1024 * 1024
    messages = queue.Queue(maxsize=3)
    with tempfile.TemporaryFile() as stderr:
        with subprocess.Popen(command, cwd=cwd, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=stderr, env=env) as process:
            def read_frames():
                # Two expected responses and one EOF; bounded even on a noisy child.
                for _ in range(3):
                    line = process.stdout.readline(limit + 1)
                    messages.put(line)
                    if not line or len(line) > limit:
                        break

            reader = threading.Thread(target=read_frames, daemon=True)
            reader.start()

            def send(message):
                process.stdin.write(json.dumps(message).encode("utf-8") + b"\n")
                process.stdin.flush()

            def next_frame(timeout):
                try:
                    return messages.get(timeout=timeout)
                except queue.Empty as exc:
                    raise RuntimeError("agent protocol response timeout") from exc

            def receive(expected_id):
                line = next_frame(15)
                if not line.endswith(b"\n") or len(line) > limit:
                    raise ValueError("agent emitted missing, oversized or unterminated frame")
                reply = json.loads(line)
                if (not isinstance(reply, dict) or reply.get("jsonrpc") != "2.0"
                        or reply.get("id") != expected_id or "error" in reply
                        or not isinstance(reply.get("result"), dict)):
                    raise ValueError("invalid agent protocol response")
                return reply["result"]

            try:
                send({"jsonrpc": "2.0", "id": "init", "method": "initialize",
                      "params": {"protocolVersion": version, "capabilities": {},
                                 "clientInfo": {"name": "nodes-package-smoke", "version": "1"}}})
                init = receive("init")
                if (init.get("protocolVersion") != version
                        or not isinstance(init.get("serverInfo"), dict)
                        or not isinstance(init.get("capabilities"), dict)):
                    raise ValueError("agent initialization contract mismatch")
                send({"jsonrpc": "2.0", "method": "notifications/initialized"})
                send({"jsonrpc": "2.0", "id": "list", "method": "tools/list"})
                listing = receive("list").get("tools")
                if not isinstance(listing, list) or not listing:
                    raise ValueError("agent returned no tools")
                names = set()
                for tool in listing:
                    if (not isinstance(tool, dict) or not isinstance(tool.get("name"), str)
                            or not tool["name"] or tool["name"] in names
                            or not isinstance(tool.get("inputSchema"), dict)):
                        raise ValueError("invalid or duplicate packaged agent tool")
                    names.add(tool["name"])
                process.stdin.close()
                if process.wait(timeout=10):
                    raise RuntimeError("agent failed to exit after protocol probe")
                if next_frame(5) != b"":
                    raise ValueError("agent emitted unexpected stdout after tools/list")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                reader.join(timeout=2)
    return {"legacy_protocol_version": version, "tools_list_count": len(names),
            "protocol_probe_ms": round((time.monotonic() - start) * 1000, 2)}


def self_test():
    # Test framing/validation on every host without requiring a real agent.
    fixture = '''
import json
import sys
mode = sys.argv[1]
for line in sys.stdin:
    message = json.loads(line)
    method = message["method"]
    if method == "notifications/initialized":
        continue
    if method == "initialize":
        result = {"protocolVersion": "2025-11-25", "serverInfo": {},
                  "capabilities": {}}
    else:
        result = {"tools": [{"name": "agent_status", "inputSchema": {}}]}
        if mode == "empty":
            result = {"tools": []}
        if mode == "duplicate":
            result["tools"] *= 2
    if mode == "noise":
        print("not JSON", flush=True)
        break
    print(json.dumps({"jsonrpc": "2.0", "id": (
        "wrong" if mode == "wrong-id" else message["id"]), "result": result}), flush=True)
if mode == "extra":
    print("extra stdout", flush=True)
'''
    with tempfile.TemporaryDirectory(prefix="nodes agent fixture ") as directory:
        root = Path(directory)
        path = root / "fake_agent.py"
        path.write_text(fixture, encoding="utf-8")
        # Independently verify that a child sees the requested CWD and PATH.
        child_env = smoke_environment()
        stdout, _ = run(Path(sys.executable).absolute(),
                        ["-c", "import json, os; print(json.dumps([os.getcwd(), os.environ.get('PATH')]))"],
                        root, env=child_env)
        actual_cwd, actual_path = json.loads(stdout)
        assert Path(actual_cwd).resolve() == root.resolve()
        assert actual_path == child_env.get("PATH")
        assert legacy_agent_smoke([sys.executable, str(path), "valid"], root)["tools_list_count"] == 1
        for mode in ("empty", "duplicate", "noise", "wrong-id", "extra"):
            try:
                legacy_agent_smoke([sys.executable, str(path), mode], root)
            except (ValueError, RuntimeError):
                continue
            raise AssertionError(f"accepted invalid agent fixture: {mode}")
    print("Packaged agent protocol self-test passed (synthetic child)")


def smoke(package, expected):
    package = package.resolve(strict=True)
    # Absolute executable paths, unrelated Unicode/spaced CWD, no developer PATH.
    with tempfile.TemporaryDirectory(prefix="NODES launch \u65e5\u672c ") as directory:
        return smoke_from_directory(package, expected, Path(directory).resolve(), smoke_environment())


def smoke_from_directory(package, expected, cwd, env):
    names = ["NODES3D", "nodes-cli"] + (["nodes-agent"] if expected else [])
    if (package / executable("nodes-agent")).exists() != expected:
        raise ValueError("agent inventory disagrees with source/manifest")
    report = {"platform": platform.system(), "architecture": platform.machine(),
              "agent_expected": expected, "gui_interactive_verified": False,
              "external_ai_verified": False, "headless_cwd": "outside_package",
              "windows_system_path_only": platform.system() == "Windows", "files": {}}
    for name in names:
        path = package / executable(name)
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"missing or unsafe executable: {path}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        report["files"][name] = {"path": str(path), "bytes": path.stat().st_size,
                                 "sha256": digest}
    gui, gui_ms = run(package / executable("NODES3D"), ["--node-catalog"], cwd, env=env)
    cli, cli_ms = run(package / executable("nodes-cli"), ["catalog"], cwd, env=env)
    # The GUI entrypoint and CLI must enumerate the same catalog.
    gui_data, cli_data = json.loads(gui), json.loads(cli)
    if not gui_data or cli_data.get("ok") is not True or gui_data != cli_data.get("result", {}).get("catalog"):
        raise ValueError("GUI/CLI catalog mismatch")
    report["files"]["NODES3D"]["headless_catalog_ms"] = gui_ms
    report["files"]["nodes-cli"]["catalog_ms"] = cli_ms
    if expected:
        # Read-only empty session: EOF and legacy initialize/tools/list must work.
        # Full transport conformance and real clients remain separate.
        output, agent_ms = run(package / executable("nodes-agent"), ["--empty"],
                               cwd, b"", env=env)
        if output.strip():
            raise ValueError("unexpected stdout on agent startup/EOF")
        report["files"]["nodes-agent"]["empty_start_exit_ms"] = agent_ms
        report["files"]["nodes-agent"].update(legacy_agent_smoke(
            [str(package / executable("nodes-agent")), "--empty"], cwd, env=env))
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("self-test")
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
    if args.command == "self-test":
        self_test()
        return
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
