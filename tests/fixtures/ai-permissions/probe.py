"""Independent candidate audit; only temporary synthetic projects are touched."""
import argparse
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading

SEED = {"api_version": 1, "edits": [
    {"op": "add", "alias": "n", "kind": "number", "position": [0, 0]},
    {"op": "set", "node": "n", "input": "value", "value": 7},
]}
SET = {"api_version": 1, "edits": [
    {"op": "set", "node": "0", "input": "value", "value": 9},
]}
REMOVE = {"api_version": 1, "edits": [{"op": "remove", "node": "0"}]}


def put(path, value):
    path.write_text(json.dumps(value), encoding="utf-8")


def snapshot(root):
    return {p.relative_to(root).as_posix(): p.read_bytes()
            for p in root.rglob("*") if p.is_file()}


def environment():
    env = os.environ.copy()
    for key in ("NODES_AI_WORKSPACE", "NODES_AI_OVERWRITE"):
        env.pop(key, None)
    return env


def cli(binary, root, args, code=None, workspace=None, grant=None):
    env = environment()
    if workspace is not None:
        env["NODES_AI_WORKSPACE"] = str(workspace)
    if grant is not None:
        env["NODES_AI_OVERWRITE"] = grant
    result = subprocess.run([str(binary), *args], cwd=root, env=env,
                            capture_output=True, timeout=30, check=False)
    response = json.loads(result.stdout)
    assert (result.returncode == 0) == (response["ok"] is True), response
    if code is None:
        assert response["ok"] is True, response
    else:
        assert response["ok"] is False, response
        assert response["error"]["code"] == code, response
    return response


def files(binary, root):
    ws = root / "workspace"
    ws.mkdir()
    put(ws / "seed.json", SEED)
    put(ws / "edit.json", SET)
    put(ws / "remove.json", REMOVE)
    (ws / "triangle.obj").write_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
                                    encoding="utf-8")
    (root / "outside.morph").write_bytes(b"outside sentinel")
    cli(binary, root, ["files", "create", "seed.json", "source.morph"], workspace=ws)
    cli(binary, root, ["files", "import", "triangle.obj", "mesh.morph"], workspace=ws)
    cli(binary, root, ["files", "export", "mesh.morph", "mesh.stl"], workspace=ws)
    cli(binary, root, ["files", "save", "source.morph", "target.morph"], workspace=ws)
    before = snapshot(root)
    operations = [
        ["load", "source.morph"],
        ["create", "seed.json", "target.morph"],
        ["save", "source.morph", "target.morph"],
        ["apply", "source.morph", "edit.json", "target.morph"],
        ["apply", "source.morph", "remove.json", "target.morph"],
        ["import", "triangle.obj", "target.morph"],
        ["export", "mesh.morph", "mesh.stl"],
    ]
    for op in operations:
        cli(binary, root, ["files", *op], "workspace_required")
        assert snapshot(root) == before, op
    # Existing files need an exact destination grant, including when a valid
    # request would delete a node. No real user files are involved.
    for op in operations[1:]:
        for grant in (None, "unrelated.morph"):
            cli(binary, root, ["files", *op], "overwrite_required",
                workspace=ws, grant=grant)
            assert snapshot(root) == before, (op, grant)
    cli(binary, root, ["files", "load", "source.morph"], workspace=ws)
    assert snapshot(root) == before
    cli(binary, root, ["files", "load", "../outside.morph"], "invalid_path", workspace=ws)
    cli(binary, root, ["files", "save", "source.morph", "../outside.morph"],
        "invalid_path", workspace=ws, grant="../outside.morph")
    assert snapshot(root) == before
    cli(binary, root, ["files", "apply", "source.morph", "edit.json", "target.morph"],
        workspace=ws, grant="target.morph")
    after = snapshot(root)
    assert after.keys() == before.keys()
    assert after["workspace/target.morph"] != before["workspace/target.morph"]
    assert all(after[k] == v for k, v in before.items() if k != "workspace/target.morph")
    print("PASS: scoped file rejections, exact bytes and authorized positive control")
    print("NOT VERIFIED: host-only environment ownership, GUI/MCP routing, OS sandbox")


class Agent:
    def __init__(self, binary, project, flags):
        self.child = subprocess.Popen([str(binary), str(project), *flags],
                                      cwd=project.parent, env=environment(),
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        self.lines = queue.Queue()
        self.ident = 0
        def read():
            for line in self.child.stdout:
                self.lines.put(line)
            self.lines.put(None)
        self.reader = threading.Thread(target=read, daemon=True)
        self.reader.start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.child.kill()
        self.child.wait(timeout=10)
        self.reader.join(timeout=10)
        self.child.stdin.close()
        self.child.stdout.close()

    def request(self, method, params):
        self.ident += 1
        params["_meta"] = {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        }
        self.child.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.ident,
                                          "method": method, "params": params}) + "\n")
        self.child.stdin.flush()
        line = self.lines.get(timeout=25)
        assert line is not None, "agent ended before reply"
        reply = json.loads(line)
        assert reply["id"] == self.ident and reply["jsonrpc"] == "2.0", reply
        return reply

    def call(self, name, args):
        return self.request("tools/call", {"name": name, "arguments": args})


def data(reply):
    assert reply["result"]["isError"] is False, reply
    return reply["result"]["structuredContent"]


def mcp(binary, cli_binary, root):
    seed = root / "seed.json"
    project = root / "source.morph"
    put(seed, SEED)
    cli(cli_binary, root, ["build", str(seed), str(project)])
    before = snapshot(root)
    for mask in range(4):
        edit = bool(mask & 1)
        export = bool(mask & 2)
        flags = (["--allow-edit"] if edit else []) + (["--allow-export"] if export else [])
        with Agent(binary, project, flags) as agent:
            status = data(agent.call("agent_status", {}))
            assert status["edit_allowed"] == edit and status["export_allowed"] == export
            ref = {"project": status["project"], "revision": status["revision"]}
            graph = data(agent.call("agent_graph", ref.copy()))
            assert graph["total"] == 1
            tools = {t["name"] for t in agent.request("tools/list", {})["result"]["tools"]}
            assert ("agent_edit" in tools) == edit
            assert ("agent_export_3mf" in tools) == export
            if not export:
                denied = agent.call("agent_export_3mf", {**ref, "node": "0"})
                assert denied["error"]["code"] == -32602, denied
            if not edit:
                for request in (SET, REMOVE):
                    denied = agent.call("agent_edit", {**ref, "request": request})
                    assert denied["error"]["code"] == -32602, denied
                    assert data(agent.call("agent_graph", ref.copy())) == graph
            else:
                # Known gap reproduction, deliberately distinct from PASS:
                # launch-level edit authority permits deletion in private RAM,
                # with no separate approval token. Never route live documents here.
                result = agent.call("agent_edit", {**ref, "request": REMOVE})
                changed = data(result)
                assert changed["revision"] == ref["revision"] + 1
                updated = data(agent.call("agent_graph", {**ref, "revision": changed["revision"]}))
                assert updated["total"] == 0
                print("KNOWN GAP REPRODUCED: launch edit grant permits private graph deletion")
            assert snapshot(root) == before
        assert snapshot(root) == before
    print("PASS: four launch flag combinations; denied edits/export and source bytes")
    print("NOT VERIFIED: host approval, read revocation, successful geometry export, GUI")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=("files", "mcp"))
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--agent", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="nodes-permission-audit-") as temp:
        if args.mode == "files":
            files(args.cli.resolve(), Path(temp))
        else:
            assert args.agent is not None
            mcp(args.agent.resolve(), args.cli.resolve(), Path(temp))


if __name__ == "__main__":
    main()
