"""Synthetic regression only: no external AI client, model or NODES binary."""
import json
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

import ai_client_connection_fixture as fixture


class ConnectionFixtureTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "space \u65e5\u672c\u8a9e"

    def invoke(self, manifest, messages):
        return subprocess.run(manifest["command"], input="".join(json.dumps(m) + "\n" for m in messages),
                              encoding="utf-8", capture_output=True, timeout=10, check=False)

    @staticmethod
    def request(method, rid=1, params=None):
        return {"jsonrpc": "2.0", "method": method, "id": rid, "params": params or {}}

    def handshake(self):
        return [self.request("initialize", params={"protocolVersion": "2025-11-25"}),
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                self.request("tools/list", 2)]

    def test_configs_and_no_overwrite(self):
        for client in fixture.CLIENTS:
            root = self.root / client
            root.parent.mkdir(exist_ok=True)
            m = fixture.prepare(root, client)
            project = root / m["project"]
            if client.startswith("opencode"):
                value = json.loads((project / "opencode.json").read_text(encoding="utf-8"))["mcp"]
                entry = value["servers"]["nodes"] if client.endswith("v2") else value["nodes"]
                actual = entry["command"]
            elif client == "codex":
                entry = tomllib.loads((project / ".codex/config.toml").read_text(encoding="utf-8"))["mcp_servers"]["nodes"]
                actual = [entry["command"], *entry["args"]]
            else:
                name = ".mcp.json" if client == "claude" else ".cursor/mcp.json"
                entry = json.loads((project / name).read_text(encoding="utf-8"))["mcpServers"]["nodes"]
                actual = [entry["command"], *entry["args"]]
            self.assertEqual(actual, m["command"])
            original = (root / "fixture.json").read_bytes()
            with self.assertRaises(FileExistsError):
                fixture.prepare(root, client)
            self.assertEqual(original, (root / "fixture.json").read_bytes())

    def test_adapter_leaves_project_empty(self):
        m = fixture.prepare(self.root, "opencode-v2", adapter=True)
        self.assertEqual(list((self.root / m["project"]).iterdir()), [])
        self.assertEqual(fixture.report(self.root)["stage"], "not_launched")

    def test_real_subprocess_legacy_fallback_and_ping(self):
        m = fixture.prepare(self.root, "opencode-v2")
        p = self.invoke(m, [self.request("server/discover", 0), *self.handshake(),
                            self.request("tools/call", 3, {"name": fixture.TOOL, "arguments": {}})])
        self.assertEqual(p.returncode, 0)
        replies = [json.loads(line) for line in p.stdout.splitlines()]
        self.assertEqual([r["id"] for r in replies], [0, 1, 2, 3])
        self.assertEqual(replies[0]["error"]["code"], -32601)
        self.assertEqual(replies[2]["result"]["tools"][0]["name"], fixture.TOOL)
        self.assertEqual(replies[3]["result"]["content"][0]["text"], "fixture-ok")
        evidence = fixture.report(self.root)
        self.assertEqual(evidence["stage"], "called")
        self.assertFalse(evidence["real_nodes_verified"])
        self.assertNotIn(m["nonce"], json.dumps(evidence))
        self.assertNotIn(str(self.root), json.dumps(evidence))

    def test_list_before_ready_is_not_discovery(self):
        m = fixture.prepare(self.root, "claude")
        p = self.invoke(m, [self.request("tools/list"), self.handshake()[0], self.request("tools/list", 2)])
        self.assertEqual(p.returncode, 0)
        self.assertEqual(fixture.report(self.root)["stage"], "initialized")

    def test_failed_launch_is_not_connection(self):
        m = fixture.prepare(self.root, "opencode-v1", fault=True)
        p = self.invoke(m, [])
        self.assertEqual(p.returncode, 3)
        self.assertEqual(fixture.report(self.root)["stage"], "launched")

    def test_separate_launches_and_no_secret_echo(self):
        m = fixture.prepare(self.root, "codex")
        self.assertEqual(self.invoke(m, self.handshake()).returncode, 0)
        p = self.invoke(m, [self.request("tools/call", params={"name": "fake-secret", "arguments": {}})])
        self.assertNotIn("fake-secret", p.stdout + p.stderr)
        evidence = fixture.report(self.root)
        self.assertEqual(evidence["runs"], 2)
        self.assertEqual(evidence["stage"], "discovered")
        self.assertEqual(evidence["counts"]["called"], 0)

    def test_wrong_nonce_and_incomplete_log(self):
        m = fixture.prepare(self.root, "cursor")
        args = [*m["command"][:-1], "wrong"]
        p = subprocess.run(args, input="", capture_output=True, text=True, timeout=10, check=False)
        self.assertEqual(p.returncode, 2)
        self.assertEqual(fixture.report(self.root)["stage"], "not_launched")
        (self.root / "events-bad.jsonl").write_bytes(b'{"partial":')
        with self.assertRaises(ValueError):
            fixture.report(self.root)

    def test_rejects_forged_sequence_and_manifest_labels(self):
        m = fixture.prepare(self.root, "opencode-v2")
        path = self.root / "events-bad.jsonl"
        path.write_text(json.dumps({"nonce": m["nonce"], "event": "called"}) + "\n", encoding="utf-8")
        with self.assertRaises(ValueError):
            fixture.report(self.root)
        path.unlink()
        m["client"] = "fake-secret"
        (self.root / "fixture.json").write_text(json.dumps(m), encoding="utf-8")
        with self.assertRaises(ValueError):
            fixture.report(self.root)

    def test_report_cli_exit_codes(self):
        m = fixture.prepare(self.root, "opencode-v2")
        command = [sys.executable, str(Path(fixture.__file__).resolve()), "report", str(self.root)]
        def run(*args):
            return subprocess.run([*command, *args], capture_output=True, text=True, timeout=10, check=False)
        self.assertEqual(run().returncode, 1)
        self.assertEqual(self.invoke(m, self.handshake()).returncode, 0)
        self.assertEqual(run().returncode, 0)
        self.assertEqual(run("--require", "called").returncode, 1)


if __name__ == "__main__":
    unittest.main()
