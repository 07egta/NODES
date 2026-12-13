"""Disposable, synthetic client-launch fixture; never a NODES MCP server."""
import argparse
import json
import secrets
import sys
import tomllib
from pathlib import Path

CLIENTS = ("opencode-v2", "opencode-v1", "claude", "codex", "cursor")
VERSIONS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
MAX = 65536
EVENTS = ("launched", "initialized", "ready", "discovered", "called")
TOOL = "fixture_ping"


def write_new(path, content):
    with path.open("x", encoding="utf-8", newline="\n") as file:
        file.write(content)


def prepare(root, client, adapter=False, fault=False):
    root.mkdir()  # Never reuse a project or overwrite settings.
    root = root.resolve()
    project = root / "\u63a5\u7d9a \u30c6\u30b9\u30c8"
    project.mkdir()
    nonce = secrets.token_hex(16)
    command = [str(Path(sys.executable).resolve()), str(Path(__file__).resolve()),
               "serve", str(root), nonce]
    manifest = {"client": client, "nonce": nonce, "command": command,
                "project": project.name, "fault": fault, "adapter": adapter}
    write_new(root / "fixture.json", json.dumps(manifest, ensure_ascii=False))
    if not adapter:
        if client.startswith("opencode"):
            entry = {"type": "local", "command": command}
            servers = {"nodes": entry}
            mcp = {"servers": servers} if client == "opencode-v2" else servers
            path, data = project / "opencode.json", {"mcp": mcp}
        elif client == "codex":
            path = project / ".codex" / "config.toml"
            path.parent.mkdir()
            # JSON basic strings emitted here also have valid TOML escapes.
            config = ("[mcp_servers.nodes]\ncommand = " + json.dumps(command[0], ensure_ascii=False)
                      + "\nargs = " + json.dumps(command[1:], ensure_ascii=False) + "\n")
            tomllib.loads(config)
            write_new(path, config)
            return manifest
        else:
            path = (project / ".mcp.json" if client == "claude"
                    else project / ".cursor" / "mcp.json")
            if client == "cursor":
                path.parent.mkdir()
            data = {"mcpServers": {"nodes": {"type": "stdio", "command": command[0],
                                             "args": command[1:]}}}
        write_new(path, json.dumps(data, ensure_ascii=False, indent=2) + "\n")
    return manifest


def load(root):
    with (root / "fixture.json").open(encoding="utf-8") as file:
        manifest = json.load(file)
    if (not isinstance(manifest, dict) or manifest.get("client") not in CLIENTS
            or type(manifest.get("adapter")) is not bool or type(manifest.get("fault")) is not bool
            or not isinstance(manifest.get("nonce"), str)
            or len(manifest["nonce"]) != 32
            or any(c not in "0123456789abcdef" for c in manifest["nonce"])):
        raise ValueError("invalid fixture manifest")
    return manifest


def serve(root, nonce):
    manifest = load(root)
    if nonce != manifest["nonce"]:
        return 2
    path = root / ("events-" + secrets.token_hex(16) + ".jsonl")
    with path.open("x", encoding="utf-8", newline="\n") as log:
        state = 0

        def advance(event):
            nonlocal state
            if EVENTS[state] != event:
                raise RuntimeError("invalid fixture transition")
            log.write(json.dumps({"nonce": nonce, "event": event}) + "\n")
            log.flush()
            state += 1

        def response(rid, *, result=None, error=None):
            message = {"jsonrpc": "2.0", "id": rid}
            if error is None:
                message["result"] = result
            else:
                message["error"] = {"code": error, "message": "fixture rejected request"}
            sys.stdout.write(json.dumps(message) + "\n")
            sys.stdout.flush()

        advance("launched")
        if manifest["fault"]:
            return 3
        while raw := sys.stdin.buffer.readline(MAX + 1):
            if len(raw) > MAX:
                return 4
            try:
                msg = json.loads(raw)
            except (ValueError, UnicodeError):
                return 4
            if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
                return 4
            method = msg.get("method")
            if not isinstance(method, str):
                return 4
            if "id" not in msg:
                if method == "notifications/initialized" and state == 2:
                    advance("ready")
                continue
            rid = msg["id"]
            if isinstance(rid, bool) or not isinstance(rid, (int, str)):
                return 4
            params = msg.get("params", {})
            if not isinstance(params, dict):
                response(rid, error=-32602)
                continue
            if method == "initialize" and state == 1:
                requested = params.get("protocolVersion")
                if not isinstance(requested, str):
                    response(rid, error=-32602)
                    continue
                version = requested if requested in VERSIONS else VERSIONS[0]
                response(rid, result={"protocolVersion": version, "capabilities": {"tools": {}},
                                      "serverInfo": {"name": "nodes-connection-fixture", "version": "1"}})
                advance("initialized")
            elif method == "ping":
                response(rid, result={})
            elif method == "tools/list" and state >= 3:
                response(rid, result={"tools": [{"name": TOOL, "description": "Synthetic ping only",
                    "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False}}]})
                if state == 3:
                    advance("discovered")
            elif (method == "tools/call" and state >= 4 and params.get("name") == TOOL
                  and params.get("arguments", {}) == {}):
                response(rid, result={"content": [{"type": "text", "text": "fixture-ok"}]})
                if state == 4:
                    advance("called")
            else:
                # Includes modern server/discover: OpenCode auto can fall back.
                response(rid, error=-32601)
    return 0


def report(root):
    manifest = load(root)
    counts = dict.fromkeys(EVENTS, 0)
    runs = sorted(root.glob("events-*.jsonl"))
    if len(runs) > 100:
        raise ValueError("too many fixture runs")
    for path in runs:
        with path.open("rb") as file:
            raw = file.read(MAX + 1)
        if len(raw) > MAX or not raw.endswith(b"\n"):
            raise ValueError("incomplete fixture log")
        lines = raw.splitlines()
        if len(lines) > len(EVENTS):
            raise ValueError("invalid fixture sequence")
        for index, line in enumerate(lines):
            event = EVENTS[index]
            if json.loads(line) != {"nonce": manifest["nonce"], "event": event}:
                raise ValueError("invalid fixture evidence")
            counts[event] += 1
    stage = next((event for event in reversed(EVENTS) if counts[event]), "not_launched")
    # Never return paths, arguments, environment, raw MCP traffic or credentials.
    return {"evidence": "synthetic_server_only", "client_config": manifest["client"],
            "adapter_mode": manifest["adapter"], "fault_mode": manifest["fault"],
            "stage": stage, "runs": len(runs), "counts": counts,
            "real_nodes_verified": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    prep = sub.add_parser("prepare")
    prep.add_argument("root", type=Path)
    prep.add_argument("--client", choices=CLIENTS, default=CLIENTS[0])
    prep.add_argument("--adapter", action="store_true", help="leave config creation to nodes-ai-connect")
    prep.add_argument("--fault", action="store_true", help="synthetic server exits on launch")
    server = sub.add_parser("serve")
    server.add_argument("root", type=Path)
    server.add_argument("nonce")
    check = sub.add_parser("report")
    check.add_argument("root", type=Path)
    check.add_argument("--require", choices=("discovered", "called"), default="discovered")
    args = parser.parse_args()
    try:
        if args.action == "prepare":
            manifest = prepare(args.root, args.client, args.adapter, args.fault)
            # Local-only instructions; paths and nonce are not report evidence.
            print(json.dumps(manifest, ensure_ascii=False, indent=2))
            return 0
        if args.action == "serve":
            return serve(args.root, args.nonce)
        result = report(args.root)
        print(json.dumps(result, ensure_ascii=True))
        return 0 if result["counts"][args.require] else 1
    except (OSError, ValueError, KeyError, TypeError, RuntimeError):
        # Avoid printing exception text, which could contain local data.
        print("fixture error (local details withheld)", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
