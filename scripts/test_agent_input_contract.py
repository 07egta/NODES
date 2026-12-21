"""Independent input contract for the #1162 nodes-agent registry.

Run with Python 3.9+ and development-only jsonschema:
    python scripts/test_agent_input_contract.py target/debug/nodes-agent
See docs/development/MCP_INPUT_CONTRACT_1162.md. No MCP SDK or CAD imports.
"""
import argparse
import copy
import json
import queue
import subprocess
import threading

from jsonschema import Draft202012Validator


MODERN = "2026-07-28"
LEGACY = "2025-11-25"
OMITTED = object()
EXTRA = "__contract_unknown__"
REQUIRED = {
    "agent_catalog": (set(), {"offset"}),
    "agent_status": (set(), set()),
    "agent_graph": ({"project", "revision"}, {"offset"}),
    "agent_node": ({"project", "revision", "node"}, set()),
    "agent_evaluate": ({"project", "revision"}, set()),
    "agent_errors": ({"project", "revision"}, {"offset"}),
    "agent_geometry": ({"project", "revision", "node"}, set()),
    "agent_preview": ({"project", "revision", "request"}, set()),
    "agent_edit": ({"project", "revision", "request"}, set()),
    "agent_export_3mf": ({"project", "revision", "node"}, set()),
}
OPTIONAL_TOOLS = {"agent_edit", "agent_export_3mf"}
OP_FIELDS = {
    "add": {"alias", "kind", "position"},
    "connect": {"from", "to", "input"},
    "set": {"node", "input", "value"},
    "disconnect": {"to", "input"},
    "reset": {"node", "input"},
    "move": {"node", "position"},
    "remove": {"node"},
}
BAD_TYPES = {
    "project": 17, "revision": "1", "node": 1, "offset": False,
    "request": [], "alias": 7, "kind": 7, "position": "0,0",
    "from": 1, "to": 1, "input": 1, "value": "42",
}


def require(condition, detail):
    if not condition:
        raise AssertionError(detail)


class Agent:
    """Bounded wait, direct JSON-RPC, one in-flight call, kill/reap on failure."""

    def __init__(self, executable, version, edit=False, export=False):
        self.version = version
        self.next_id = 0
        self.lines = queue.Queue()
        argv = [executable, "--empty"]
        if edit:
            argv.append("--allow-edit")
        if export:
            argv.append("--allow-export")
        self.process = subprocess.Popen(
            argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
        )
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        try:
            for line in self.process.stdout:
                self.lines.put(line)
        finally:
            self.lines.put(None)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait(timeout=20)
        self.reader.join(timeout=20)
        self.process.stdin.close()
        self.process.stdout.close()

    def send(self, message):
        self.process.stdin.write(json.dumps(message, allow_nan=False) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.next_id += 1
        params = dict(params)
        if self.version == MODERN:
            params["_meta"] = {
                "io.modelcontextprotocol/protocolVersion": MODERN,
                "io.modelcontextprotocol/clientInfo": {
                    "name": "independent-contract", "version": "1",
                },
                "io.modelcontextprotocol/clientCapabilities": {},
            }
        self.send({
            "jsonrpc": "2.0", "id": self.next_id,
            "method": method, "params": params,
        })
        try:
            line = self.lines.get(timeout=20)
        except queue.Empty as error:
            raise AssertionError(f"timeout: {method}") from error
        require(line is not None, f"unexpected EOF: {method}")
        response = json.loads(line)
        require(response.get("jsonrpc") == "2.0", response)
        require(response.get("id") == self.next_id, response)
        require(("result" in response) != ("error" in response), response)
        if "result" in response:
            result = response["result"]
            if self.version == MODERN:
                require(result.get("resultType") == "complete", response)
            else:
                require("resultType" not in result, response)
        return response

    def initialize(self):
        if self.version == LEGACY:
            result = self.request("initialize", {
                "protocolVersion": LEGACY, "capabilities": {},
                "clientInfo": {"name": "independent-contract", "version": "1"},
            })["result"]
            require(result["protocolVersion"] == LEGACY, result)
            require("tools" in result["capabilities"], result)
            self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def tool(self, name, arguments=OMITTED, **extra):
        params = {"name": name, **extra}
        if arguments is not OMITTED:
            params["arguments"] = arguments
        return self.request("tools/call", params)


def outcome(response):
    """Return kind, error feedback, successful structured payload."""
    if "error" in response:
        error = response["error"]
        require(isinstance(error.get("code"), int), response)
        require(isinstance(error.get("message"), str), response)
        return "rpc", error["message"], error["code"]
    result = response["result"]
    require(isinstance(result.get("isError"), bool), response)
    require(isinstance(result.get("content"), list) and result["content"], response)
    text = result["content"][0]
    require(text.get("type") == "text" and isinstance(text.get("text"), str), response)
    if result["isError"]:
        require(bool(text["text"]), response)
        require("structuredContent" not in result, response)
        return "tool_error", text["text"], None
    require(isinstance(result.get("structuredContent"), dict), response)
    return "ok", "", result["structuredContent"]


def registry(agent, edit, export):
    agent.initialize()
    response = agent.request("tools/list", {})["result"]
    entries = response["tools"]
    require(isinstance(entries, list), response)
    require("nextCursor" not in response, response)
    require(entries == agent.request("tools/list", {})["result"]["tools"],
            "tools/list ordering/schema changed without state change")
    names = [entry["name"] for entry in entries]
    expected = set(REQUIRED) - OPTIONAL_TOOLS
    if edit:
        expected.add("agent_edit")
    if export:
        expected.add("agent_export_3mf")
    require(len(names) == len(set(names)) and set(names) == expected, names)
    require(agent.request("tools/list", {"cursor": "never-issued"})["error"]["code"]
            == -32602, "unexpected invalid cursor response")
    schemas = {}
    for entry in entries:
        name = entry["name"]
        schema = entry["inputSchema"]
        Draft202012Validator.check_schema(schema)
        require(schema.get("type") == "object", (name, schema))
        require(schema.get("additionalProperties") is False, (name, schema))
        required, optional = REQUIRED[name]
        require(set(schema.get("required", [])) == required, (name, schema))
        require(set(schema.get("properties", {})) == required | optional, (name, schema))
        schemas[name] = schema
    for name in ("agent_preview", "agent_edit"):
        if name not in schemas:
            continue
        request = schemas[name]["properties"]["request"]
        require(request["additionalProperties"] is False, request)
        require(set(request["required"]) == {"api_version", "edits"}, request)
        require(request["properties"]["api_version"]["const"] == 1, request)
        edits = request["properties"]["edits"]
        require((edits["minItems"], edits["maxItems"]) == (1, 128), edits)
        variants = edits["items"]["oneOf"]
        seen = set()
        for variant in variants:
            op = variant["properties"]["op"]["const"]
            require(op in OP_FIELDS and op not in seen, variant)
            seen.add(op)
            fields = OP_FIELDS[op] | {"op"}
            require(set(variant["required"]) == fields, variant)
            require(set(variant["properties"]) == fields, variant)
            require(variant["additionalProperties"] is False, variant)
        require(seen == set(OP_FIELDS), seen)
    return schemas


class Contract:
    def __init__(self, agent, schemas):
        self.agent = agent
        self.validators = {
            name: Draft202012Validator(schema) for name, schema in schemas.items()
        }
        self.count = 0
        self.gaps = []

    def case(self, label, name, args, schema_ok, expected, gap=None):
        schema_input = {} if args is OMITTED else args
        actual_schema = self.validators[name].is_valid(schema_input)
        require(actual_schema == schema_ok,
                (label, "schema", schema_ok, actual_schema, schema_input))
        response = self.agent.tool(name, args)
        actual, feedback, data = outcome(response)
        require(actual == expected, (label, "runtime", expected, response))
        if actual == "rpc":
            require(data == -32602, (label, response))
        if gap:
            require(actual_schema and actual == "tool_error", (label, response))
            self.gaps.append((label, gap, feedback))
        self.count += 1
        return data

    def good(self, name, args=OMITTED):
        return self.case(f"{name}: valid", name, args, True, "ok")

    def reject(self, name, args, label):
        self.case(label, name, args, False, "tool_error")

    def gap(self, name, args, label, category):
        self.case(label, name, args, True, "tool_error", category)


def exercise(agent, schemas):
    c = Contract(agent, schemas)
    c.good("agent_catalog")
    c.good("agent_catalog", {"offset": 0})
    c.good("agent_status")
    status = c.good("agent_status", {})
    project = status["project"]
    require(status["revision"] == 0 and status["node_count"] == 0, status)

    def transaction(base, edits):
        return {**base, "request": {"api_version": 1, "edits": edits}}

    start = {"project": project, "revision": 0}
    initial = [
        {"op": "add", "alias": "box", "kind": "box", "position": [0, 0]},
        {"op": "add", "alias": "n", "kind": "number", "position": [0, 0]},
        {"op": "add", "alias": "sum", "kind": "add", "position": [200, 0]},
        {"op": "connect", "from": "n", "to": "sum", "input": "a"},
    ]
    c.good("agent_preview", transaction(start, initial))
    created = c.good("agent_edit", transaction(start, initial))
    require(created["revision"] == 1, created)
    box, n, total = (created["aliases"][key] for key in ("box", "n", "sum"))
    base = {"project": project, "revision": 1}
    node = {**base, "node": box}
    c.good("agent_graph", base)
    c.good("agent_graph", {**base, "offset": 0})
    c.good("agent_node", node)
    c.good("agent_evaluate", base)
    c.good("agent_errors", base)
    c.good("agent_errors", {**base, "offset": 0})
    c.good("agent_geometry", node)
    c.good("agent_export_3mf", node)
    variants = [
        {"op": "add", "alias": "new", "kind": "number", "position": [20, 30]},
        {"op": "connect", "from": n, "to": total, "input": "b"},
        {"op": "set", "node": n, "input": "value", "value": 42},
        {"op": "disconnect", "to": total, "input": "a"},
        {"op": "reset", "node": n, "input": "value"},
        {"op": "move", "node": n, "position": [10, 20]},
        {"op": "remove", "node": total},
    ]
    preview = transaction(base, [variants[0]])
    valid = {
        "agent_catalog": {"offset": 0}, "agent_status": {},
        "agent_graph": {**base, "offset": 0}, "agent_node": node,
        "agent_evaluate": base, "agent_errors": {**base, "offset": 0},
        "agent_geometry": node, "agent_preview": preview,
        "agent_edit": preview, "agent_export_3mf": node,
    }
    # Each required field alone is removed; each advertised field gets a wrong
    # type, null and an unknown sibling. Valid runtime state avoids false
    # positives caused by revision errors or unavailable evaluation.
    for name, args in valid.items():
        required, optional = REQUIRED[name]
        for field in sorted(required):
            c.reject(name, {k: v for k, v in args.items() if k != field},
                     f"{name}: missing {field}")
        for field in sorted(required | optional):
            c.reject(name, {**args, field: BAD_TYPES[field]}, f"{name}: type {field}")
            c.reject(name, {**args, field: None}, f"{name}: null {field}")
        c.reject(name, {**args, EXTRA: 1}, f"{name}: unknown argument")
        for invalid in (None, [], "invalid", 7, False):
            c.case(f"{name}: non-object {invalid!r}", name, invalid, False, "rpc")
        if required:
            c.case(f"{name}: omitted arguments", name, OMITTED, False, "tool_error")

    # Every discriminated operation has a positive preview in valid context.
    # Negative cases are run against both entry points, with no successful
    # mutation expected from the actual edit tool.
    for edit in variants:
        op = edit["op"]
        c.good("agent_preview", transaction(base, [edit]))
        for name in ("agent_preview", "agent_edit"):
            for field in sorted(OP_FIELDS[op] | {"op"}):
                missing = {k: v for k, v in edit.items() if k != field}
                c.reject(name, transaction(base, [missing]), f"{name}/{op}: missing {field}")
                wrong = {**edit, field: BAD_TYPES.get(field, 7)}
                c.reject(name, transaction(base, [wrong]), f"{name}/{op}: type {field}")
            c.reject(name, transaction(base, [{**edit, EXTRA: 1}]),
                     f"{name}/{op}: unknown nested field")
    for name in ("agent_preview", "agent_edit"):
        for request in (
            {"edits": [variants[0]]},
            {"api_version": 1},
            {"api_version": 2, "edits": [variants[0]]},
            {"api_version": 1, "edits": []},
            {"api_version": 1, "edits": [variants[0]] * 129},
            {"api_version": 1, "edits": [{**variants[0], "op": "unsupported"}]},
            {"api_version": 1, "edits": [variants[0]], EXTRA: True},
            {"api_version": 1, "edits": [{**variants[0], "position": [0]}]},
            {"api_version": 1, "edits": [{**variants[0], "position": [0, 0, 0]}]},
        ):
            c.reject(name, {**base, "request": request}, f"{name}: malformed request {len(request)}")
        float_version = copy.deepcopy(preview)
        float_version["request"]["api_version"] = 1.0
        c.gap(name, float_version, f"{name}: integral float API version", "representation")
        c.gap(name, transaction(base, [{**variants[0], "kind": "not_a_node_kind"}]),
              f"{name}: unadvertised kind domain", "domain")
        c.gap(name, transaction(base, [{**variants[0], "alias": "bad alias"}]),
              f"{name}: invalid alias alphabet", "domain")
    for name in ("agent_catalog", "agent_graph", "agent_errors"):
        args = valid[name]
        c.reject(name, {**args, "offset": -1}, f"{name}: negative offset")
        c.reject(name, {**args, "offset": 0.5}, f"{name}: fractional offset")
        c.gap(name, {**args, "offset": 0.0}, f"{name}: integral float offset", "representation")
        c.gap(name, {**args, "offset": 2**64}, f"{name}: offset overflow", "range")
    for name in sorted(set(valid) - {"agent_catalog", "agent_status"}):
        args = valid[name]
        c.reject(name, {**args, "revision": -1}, f"{name}: negative revision")
        c.reject(name, {**args, "project": ""}, f"{name}: empty project")
        # Never invoke a possibly mutating valid edit with a matching revision
        # if a future decoder starts accepting integral float revisions.
        if name == "agent_edit":
            continue
        c.gap(name, {**args, "revision": 1.0}, f"{name}: integral float revision", "representation")
        c.gap(name, {**args, "revision": 2**64}, f"{name}: revision overflow", "range")
    for name in ("agent_node", "agent_geometry", "agent_export_3mf"):
        c.reject(name, {**node, "node": "01"}, f"{name}: leading zero ID")
        c.gap(name, {**node, "node": str(2**64)}, f"{name}: node ID overflow", "range")

    unknown = outcome(agent.tool("contract_unknown_tool", {}))
    require(unknown[0] == "rpc" and unknown[2] == -32602, unknown)
    # An extra property in RPC params is not an extra tool argument. Record the
    # existing extension-tolerant behavior, not an inputSchema violation.
    require(outcome(agent.tool("agent_status", {}, **{EXTRA: True}))[0] == "ok",
            "top-level params extension behavior changed")
    final = c.good("agent_status", {})
    require(final["revision"] == 1 and final["node_count"] == 3, final)
    require(final["evaluated"] is True, final)
    return c


def run(executable, strict):
    total_cases = 0
    total_gaps = 0
    previous = None
    for version in (MODERN, LEGACY):
        for edit, export in ((False, False), (True, False), (False, True), (True, True)):
            with Agent(executable, version, edit, export) as agent:
                schemas = registry(agent, edit, export)
                if not (edit and export):
                    continue
                if previous is not None:
                    require(schemas == previous, "legacy/modern inputSchema divergence")
                previous = schemas
                contract = exercise(agent, schemas)
                total_cases += contract.count
                for label, category, feedback in contract.gaps:
                    print(json.dumps({"version": version, "case": label, "gap": category,
                                      "feedback": feedback}, ensure_ascii=False))
                total_gaps += sum(category != "domain" for _, category, _ in contract.gaps)
                print(f"{version}: {contract.count} cases, {len(contract.gaps)} documented gaps")
    print(f"{total_cases} calls checked; {total_gaps} structural gaps (both versions).")
    if strict and total_gaps:
        raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", help="built nodes-agent executable")
    parser.add_argument("--strict", action="store_true",
                        help="also fail on documented structural schema/runtime gaps")
    options = parser.parse_args()
    run(options.executable, options.strict)
