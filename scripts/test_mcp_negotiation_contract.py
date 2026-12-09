#!/usr/bin/env python3
"""Independent stdio client for the pinned nodes-agent negotiation contract.

Usage: python scripts/test_mcp_negotiation_contract.py /absolute/path/to/nodes-agent --sha <source SHA>
Only a disposable --empty workspace is opened; no network, SDK, project or tool mutation.
The source SHA is operator supplied, not a build attestation. The executable is hashed.
"""
import argparse
import hashlib
import json
from pathlib import Path
import queue
import subprocess
import threading
import time

MODERN = "2026-07-28"
LEGACY = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
VERSIONS = (MODERN,) + LEGACY
PREFIX = "io.modelcontextprotocol/"
BASE_TOOLS = {
    "agent_catalog", "agent_status", "agent_graph", "agent_node",
    "agent_evaluate", "agent_errors", "agent_geometry", "agent_preview",
}
OPTIONAL = {"--allow-edit": "agent_edit", "--allow-export": "agent_export_3mf"}
LIMIT = 1024 * 1024
WAIT = 15


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def metadata(version=MODERN, capabilities=None, identity=False):
    result = {
        PREFIX + "protocolVersion": version,
        PREFIX + "clientCapabilities": {} if capabilities is None else capabilities,
    }
    if identity:
        result[PREFIX + "clientInfo"] = {"name": "local-fixture", "version": "1"}
    return {"_meta": result}


def identity(info):
    require(isinstance(info, dict), "missing server identity")
    require(info.get("name") == "nodes-agent", "unexpected server name")
    require(isinstance(info.get("version"), str) and bool(info["version"]),
            "missing server version")


def capabilities(value):
    # Deliberately exact for this candidate, not a universal MCP restriction.
    require(value == {"tools": {}}, "unexpected or missing advertised capability")


class Client:
    def __init__(self, binary, flags):
        self.child = subprocess.Popen(
            [str(binary), "--empty", *flags], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
        self.received = queue.Queue(maxsize=8)
        self.sequence = 0
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        try:
            while True:
                line = self.child.stdout.readline(LIMIT + 1)
                if not line:
                    self.received.put(None)
                    return
                require(len(line) <= LIMIT and line.endswith(b"\n"),
                        "invalid or oversized stdout frame")
                self.received.put(json.loads(line.decode("utf-8")))
        except Exception as error:
            self.received.put(error)

    def send(self, method, params, request_id=None):
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if request_id is not None:
            message["id"] = request_id
        self.child.stdin.write(json.dumps(message).encode("utf-8") + b"\n")
        self.child.stdin.flush()

    def request(self, method, params):
        self.sequence += 1
        request_id = "fixture-" + str(self.sequence)
        self.send(method, params, request_id)
        try:
            response = self.received.get(timeout=WAIT)
        except queue.Empty as error:
            raise AssertionError("no response to " + method) from error
        require(isinstance(response, dict), "invalid response: " + repr(response))
        require(response.get("jsonrpc") == "2.0" and response.get("id") == request_id,
                "unexpected response ID or reply to notification")
        require(("result" in response) != ("error" in response), "invalid response envelope")
        return response

    def success(self, method, params, modern):
        response = self.request(method, params)
        require("result" in response, method + " failed: " + repr(response))
        result = response["result"]
        require(isinstance(result, dict), "result is not an object")
        if modern:
            require(result.get("resultType") == "complete", "missing modern resultType")
            identity(result.get("_meta", {}).get(PREFIX + "serverInfo"))
        else:
            require("resultType" not in result, "modern resultType leaked into legacy")
        return result

    def error(self, method, params, code):
        response = self.request(method, params)
        require(response.get("error", {}).get("code") == code,
                method + " unexpected error: " + repr(response))
        return response["error"]

    def finish(self):
        start = time.monotonic()
        self.child.stdin.close()
        try:
            exit_code = self.child.wait(timeout=WAIT)
        except subprocess.TimeoutExpired as error:
            raise AssertionError("idle EOF required forced termination") from error
        require(exit_code == 0, "nonzero exit after idle EOF")
        require(self.received.get(timeout=WAIT) is None, "unexpected trailing stdout")
        return round((time.monotonic() - start) * 1000, 2)

    def cleanup(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(timeout=WAIT)
        self.child.stdin.close()
        self.child.stdout.close()


def listed(client, params, modern, flags, version):
    result = client.success("tools/list", params, modern)
    entries = result.get("tools")
    require(isinstance(entries, list), "missing tools list")
    names = [entry["name"] for entry in entries]
    expected = BASE_TOOLS | {OPTIONAL[flag] for flag in flags}
    require(len(names) == len(set(names)) and set(names) == expected,
            "tool availability differs from declared launch permissions")
    require("nextCursor" not in result, "unexpected pagination cursor")
    if version in LEGACY[2:]:
        require(all("outputSchema" not in entry for entry in entries),
                "older client got modern outputSchema")
    # Advertised tools capability does not imply prompts/resources/completion support.
    for method, extra in (
        ("prompts/list", {}),
        ("resources/list", {}),
        ("resources/templates/list", {}),
        ("completion/complete", {"ref": {"type": "ref/prompt", "name": "fixture"},
                                 "argument": {"name": "x", "value": ""}}),
    ):
        client.error(method, {**params, **extra}, -32601)
    return len(names)


def legacy_case(client, requested, flags):
    result = client.success("initialize", {
        "protocolVersion": requested,
        "capabilities": {"roots": {"listChanged": True}, "sampling": {}},
        "clientInfo": {"name": "local-fixture", "version": "1"},
    }, False)
    chosen = requested if requested in LEGACY else LEGACY[0]
    require(result.get("protocolVersion") == chosen, "incorrect legacy version")
    identity(result.get("serverInfo"))
    capabilities(result.get("capabilities"))
    client.error("tools/list", {}, -32602)
    client.send("notifications/initialized", {})
    client.success("ping", {}, False)  # Also catches a reply to initialized.
    count = listed(client, {}, False, flags, chosen)
    client.error("initialize", {"protocolVersion": chosen, "capabilities": {},
                               "clientInfo": {"name": "fixture", "version": "1"}}, -32600)
    return {"negotiated": chosen, "tools": count}


def modern_case(client, flags, discover):
    if discover:
        result = client.success("server/discover", metadata(identity=True), True)
        require(set(result.get("supportedVersions", [])) == set(VERSIONS),
                "incorrect discovery versions")
        capabilities(result.get("capabilities"))
    else:
        client.success("ping", metadata(), True)
    params = metadata(capabilities={"elicitation": {"form": {}}}, identity=True)
    count = listed(client, params, True, flags, MODERN)
    # The next request is independent of the previous request's client metadata.
    client.success("ping", metadata(), True)
    client.error("ping", {"_meta": {PREFIX + "protocolVersion": MODERN}}, -32602)
    unsupported = client.error("ping", metadata("1900-01-01"), -32022)
    data = unsupported.get("data", {})
    require(data.get("requested") == "1900-01-01" and
            set(data.get("supported", [])) == set(VERSIONS), "bad version-error data")
    client.success("ping", metadata(), True)
    return {"negotiated": MODERN, "tools": count, "discovery": discover}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--sha", required=True, help="operator supplied source commit")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    require(binary.is_file(), "binary must be a file")
    require(len(args.sha) == 40 and all(c in "0123456789abcdef" for c in args.sha),
            "supply full lowercase Git SHA")
    cases = []
    flags_matrix = [(), ("--allow-edit",), ("--allow-export",), tuple(OPTIONAL)]
    for flags in flags_matrix:
        for version in LEGACY + (MODERN, "1900-01-01"):
            cases.append(("legacy:" + version, flags, version, False))
        for discover in (True, False):
            cases.append(("modern:" + ("discover" if discover else "direct"),
                          flags, MODERN, discover))
    receipts = []
    for name, flags, version, discover in cases:
        receipt = {"case": name, "flags": list(flags)}
        client = None
        try:
            client = Client(binary, flags)
            details = (modern_case(client, flags, discover) if name.startswith("modern:")
                       else legacy_case(client, version, flags))
            receipt.update(details, idle_eof_ms=client.finish(), status="PASS")
        except Exception as error:
            receipt.update(status="FAIL", error=str(error))
        finally:
            if client is not None:
                client.cleanup()
        receipts.append(receipt)
    report = {"source_sha_operator_supplied": args.sha,
              "binary_sha256": hashlib.file_digest(binary.open("rb"), "sha256").hexdigest(),
              "python": __import__("platform").python_version(),
              "platform": __import__("platform").platform(),
              "cases": receipts}
    print(json.dumps(report, indent=2))
    return int(any(case["status"] != "PASS" for case in receipts))


if __name__ == "__main__":
    raise SystemExit(main())
