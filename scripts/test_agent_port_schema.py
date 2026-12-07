"""Independent JSON Schema Draft 2020-12 checks against actual nodes-agent.
Usage: python scripts/test_agent_port_schema.py target/debug/nodes-agent
Requires the development-only Python jsonschema package; not needed for CAD.
"""
import json
import subprocess
import sys

from jsonschema import Draft202012Validator


def exercise(executable):
    with subprocess.Popen(
        [executable, "--empty", "--allow-edit"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8",
    ) as process:
        request_id = 0

        def request(method, params):
            nonlocal request_id
            request_id += 1
            params["_meta"] = {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
            }
            process.stdin.write(json.dumps({
                "jsonrpc": "2.0", "id": request_id,
                "method": method, "params": params,
            }) + "\n")
            process.stdin.flush()
            response = json.loads(process.stdout.readline())
            assert response["id"] == request_id, response
            return response

        try:
            registry = request("tools/list", {})["result"]["tools"]
            schemas = {tool["name"]: tool for tool in registry}
            for name in ("agent_port_graph", "agent_port_output", "agent_port_connect"):
                for key in ("inputSchema", "outputSchema"):
                    Draft202012Validator.check_schema(schemas[name][key])

            def invoke(name, args, valid=True, success=True):
                validator = Draft202012Validator(schemas[name]["inputSchema"])
                assert validator.is_valid(args) == valid, (name, args)
                response = request("tools/call", {"name": name, "arguments": args})
                result = response["result"]
                assert result["isError"] == (not success), response
                data = result["structuredContent"]
                if success:
                    Draft202012Validator(schemas[name]["outputSchema"]).validate(data)
                return data

            project = invoke("agent_status", {})["project"]
            result = invoke("agent_edit", {
                "project": project, "revision": 0, "request": {
                    "api_version": 1, "edits": [
                        {"op": "add", "alias": "p", "kind": "point", "position": [0, 0]},
                        {"op": "set", "node": "p", "input": "x", "value": 2},
                        {"op": "set", "node": "p", "input": "z", "value": 19},
                        {"op": "add", "alias": "sum", "kind": "add", "position": [200, 0]},
                        {"op": "set", "node": "sum", "input": "b", "value": 100},
                    ],
                },
            })
            p, target = result["aliases"]["p"], result["aliases"]["sum"]
            base = {"project": project, "revision": 1}
            graph = invoke("agent_port_graph", base)
            assert [port["id"] for port in graph["nodes"][0]["outputs"]] == [0, 1, 2, 3]
            for port, expected in ((1, 2), (3, 19)):
                data = invoke("agent_port_output", {**base, "node": p, "port": port})
                assert data["branch"]["items"][0]["value"] == expected
            invoke("agent_port_output", {**base, "node": p, "port": 99}, success=False)
            invoke("agent_port_output", {**base, "node": p, "port": "3"},
                   valid=False, success=False)
            args = {**base, "to": target, "input": "a", "expected": None,
                    "from": {"node": p, "port": 3}}
            invoke("agent_port_connect", {k: v for k, v in args.items() if k != "expected"},
                   valid=False, success=False)
            assert invoke("agent_port_connect", args)["revision"] == 2
            invoke("agent_port_connect", args, success=False)
            base["revision"] = 2
            result = invoke("agent_port_output", {**base, "node": target, "port": 0})
            assert result["branch"]["items"][0]["value"] == 119
            graph = invoke("agent_port_graph", base)
            assert graph["nodes"][1]["inputs"][0]["from"] == {"node": p, "port": 3}
            # The schema must reject contradictory success/error state.
            result["state"] = "error"
            assert not Draft202012Validator(
                schemas["agent_port_output"]["outputSchema"]
            ).is_valid(result)
        finally:
            process.kill()
    print("agent port JSON Schema contract passed")


if __name__ == "__main__":
    exercise(sys.argv[1])
