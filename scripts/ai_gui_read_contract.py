"""Read-only live GUI client contract probe for #1468; standard library only.

Connection JSON is read from stdin (never command arguments or output).
Expected fixture JSON is a separate, non-secret file.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import unittest


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_response(response, expected):
    require(isinstance(response, dict) and response.get("ok") is True,
            "inspect failed")
    require(type(response.get("revision")) is int and response["revision"] >= 0,
            "invalid revision")
    require(response.get("evaluation_pending") is False, "evaluation not idle")
    graph = response.get("graph")
    document = response.get("document")
    require(isinstance(graph, dict) and isinstance(document, dict),
            "missing graph/document (requires #1468)")
    nodes = graph.get("nodes")
    selected = response.get("selected_nodes")
    require(isinstance(nodes, list) and isinstance(selected, list),
            "missing node list or selection")
    require(all(isinstance(n, dict) and type(n.get("id")) is int
                and isinstance(n.get("name"), str) for n in nodes),
            "invalid node row")
    ids = [n["id"] for n in nodes]
    require(len(set(ids)) == len(ids), "duplicate graph IDs")
    require(all(type(n) is int for n in selected), "invalid selection ID")
    require(selected == sorted(set(selected)) and set(selected) <= set(ids),
            "selection not a unique subset of graph")
    require({str(n["id"]): n["name"] for n in nodes} == expected["nodes"],
            "unexpected node ID/name mapping")
    require(selected == expected["selected_nodes"], "unexpected selection")
    require(document.get("name") == expected["name"], "unexpected document")
    require(type(document.get("dirty")) is bool
            and document["dirty"] is expected["dirty"], "unexpected dirty state")
    require(document.get("queued") is False and document.get("worker_failed") is False,
            "document not idle or worker failed")
    require(document.get("in_flight_revision") is None, "evaluation in flight")
    require(type(document.get("evaluation_revision")) is int
            and document.get("result_revision") == document["evaluation_revision"],
            "no current evaluation result")
    require("token" not in response and "endpoint" not in response,
            "unexpected top-level connection fields")


def compare(before, after, expected):
    check_response(before, expected)
    check_response(after, expected)
    # Compare the complete response, not just counts or a subset of fields.
    require(before == after, "observable state changed between inspect calls")


def digest(path):
    return hashlib.sha256(path.read_bytes()).digest()


def live(args):
    expected = json.loads(args.expected.read_text(encoding="utf-8"))
    raw = sys.stdin.buffer.read(1024 * 1024 + 1)
    require(0 < len(raw) <= 1024 * 1024, "invalid connection input size")
    connection = json.loads(raw)
    require(isinstance(connection, dict)
            and set(connection) == {"protocol", "endpoint", "token"},
            "invalid connection descriptor")
    request = json.dumps({"connection": connection, "command": {"op": "inspect"}},
                         ensure_ascii=False).encode("utf-8")
    source_before = digest(args.saved_project) if args.saved_project else None

    def inspect():
        # No shell, no credentials on argv, no edit/select/save, no replay.
        proc = subprocess.run([str(args.client.resolve())], input=request,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              timeout=10, check=False)
        require(proc.returncode == 0, "client returned failure")
        require(len(proc.stdout) <= 1024 * 1024 + 1, "response too large")
        return json.loads(proc.stdout)

    first, second = inspect(), inspect()
    compare(first, second, expected)
    if args.saved_project:
        require(digest(args.saved_project) == source_before, "saved file bytes changed")
    print("PASS: two actual inspect responses matched independent expectations "
          "and each other; saved file checked only if supplied.")


class SyntheticChecks(unittest.TestCase):
    def setUp(self):
        self.expected = {"nodes": {"4": "数値", "7": "箱"},
                         "selected_nodes": [7], "name": "テスト", "dirty": False}
        self.response = {
            "ok": True, "revision": 9, "evaluation_pending": False,
            "graph": {"nodes": [{"id": 4, "name": "数値"}, {"id": 7, "name": "箱"}]},
            "selected_nodes": [7],
            "document": {"name": "テスト", "dirty": False, "queued": False,
                         "worker_failed": False, "in_flight_revision": None,
                         "evaluation_revision": 2, "result_revision": 2},
        }

    def test_stable(self):
        compare(self.response, self.response, self.expected)

    def test_revision_change(self):
        with self.assertRaises(ValueError):
            compare(self.response, dict(self.response, revision=10), self.expected)

    def test_selection_mismatch(self):
        with self.assertRaises(ValueError):
            compare(self.response, dict(self.response, selected_nodes=[4]), self.expected)

    def test_missing_document_and_stale_result(self):
        for change in ({"document": None},
                       {"document": dict(self.response["document"], result_revision=1)}):
            with self.assertRaises(ValueError):
                compare(self.response, dict(self.response, **change), self.expected)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--client", type=Path)
    parser.add_argument("--expected", type=Path)
    parser.add_argument("--saved-project", type=Path)
    args = parser.parse_args()
    if args.self_test:
        result = unittest.TextTestRunner().run(
            unittest.defaultTestLoader.loadTestsFromTestCase(SyntheticChecks))
        return 0 if result.wasSuccessful() else 1
    if not args.client or not args.expected:
        parser.error("live mode requires --client and --expected")
    try:
        live(args)
        return 0
    except (ValueError, TypeError, KeyError, OSError, subprocess.SubprocessError):
        # Do not print exception text: JSON parse errors or subprocess details
        # might expose connection data or private project information.
        print("FAIL: inspect contract or invocation failed; no state claim.", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
