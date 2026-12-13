"""Developer-only cancellation observer self-tests; no NODES provider exists here."""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import socket
import threading
import unittest

CORPUS = Path(__file__).resolve().parents[1] / "tests/fixtures/local-llm-settings/scenarios.json"
FIXTURE = json.loads(CORPUS.read_text(encoding="utf-8"))
DELTA = b'data: {"choices":[{"delta":{"content":"partial"}}]}\r\n\r\n'
DEADLINE = 5


class Observer(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(DEADLINE)

    def log_message(self, *_args):
        pass

    def do_POST(self):
        peer = self.server
        try:
            if (self.path != "/v1/chat/completions"
                    or self.headers.get("Authorization") is not None
                    or self.headers.get("Proxy-Authorization") is not None):
                peer.outcome = "unexpected-request"
                return
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= 4096:
                peer.outcome = "unexpected-request"
                return
            body = json.loads(self.rfile.read(length))
            if body != peer.synthetic_body:
                peer.outcome = "unexpected-request"
                return
            if peer.stage == "after_delta":
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(DELTA)
                self.wfile.flush()
            peer.ready.set()
            self.connection.settimeout(peer.observe_timeout)
            try:
                peer.outcome = "disconnect" if self.connection.recv(1) == b"" else "unexpected-data"
            except ConnectionResetError:
                peer.outcome = "disconnect"
            except TimeoutError:
                peer.outcome = "timeout"
        finally:
            peer.finished.set()


class FixtureTests(unittest.TestCase):
    def test_settings_corpus(self):
        self.assertEqual(FIXTURE["version"], 1)
        self.assertIsNone(FIXTURE["product_result"])
        self.assertEqual(FIXTURE["endpoint_template"], "http://127.0.0.1:{port}/v1")
        self.assertEqual(FIXTURE["models"], ["fixture-small", "fixture-large"])
        self.assertEqual(FIXTURE["prompt"], "synthetic")
        cases = FIXTURE["cases"]
        self.assertEqual(len(cases), 7)
        self.assertEqual({c["id"] for c in cases}, {
            "endpoint-switch", "model-switch", "unknown-model", "connection-failure",
            "cancel-before-headers", "cancel-after-delta", "no-cancel-control",
        })
        for case in cases:
            self.assertEqual(set(case), {"id", "peer", "model", "expect"})
            self.assertTrue(case["expect"])
        self.assertNotIn("authorization", CORPUS.read_text(encoding="utf-8").lower())

    def exercise(self, case_id, cancel):
        case = next(c for c in FIXTURE["cases"] if c["id"] == case_id)
        with HTTPServer(("127.0.0.1", 0), Observer) as peer:
            peer.stage = case["peer"]
            peer.synthetic_body = {"model": case["model"], "stream": True,
                                   "messages": [{"role": "user", "content": FIXTURE["prompt"]}]}
            peer.ready = threading.Event()
            peer.finished = threading.Event()
            peer.outcome = None
            peer.timeout = DEADLINE
            peer.observe_timeout = DEADLINE if cancel else 0.2
            worker = threading.Thread(target=peer.handle_request, daemon=True)
            worker.start()
            try:
                with socket.create_connection(("127.0.0.1", peer.server_port), timeout=DEADLINE) as client:
                    body = json.dumps(peer.synthetic_body).encode("utf-8")
                    client.sendall(b"POST /v1/chat/completions HTTP/1.0\r\n"
                                   b"Host: 127.0.0.1\r\nContent-Type: application/json\r\n"
                                   + f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body)
                    self.assertTrue(peer.ready.wait(DEADLINE), "request not received")
                    if peer.stage == "after_delta":
                        received = b""
                        while DELTA not in received:
                            chunk = client.recv(1024)
                            self.assertTrue(chunk, "premature EOF")
                            received += chunk
                            self.assertLessEqual(len(received), 4096)
                        self.assertIn(b"200 OK", received)
                        self.assertNotIn(b"[DONE]", received)
                    if cancel:
                        # Explicit local transport cancellation, not a read timeout.
                        client.shutdown(socket.SHUT_RDWR)
                    self.assertTrue(peer.finished.wait(DEADLINE + 1), "observer did not finish")
                    self.assertEqual(peer.outcome, "disconnect" if cancel else "timeout")
            finally:
                worker.join(DEADLINE + 1)
                self.assertFalse(worker.is_alive(), "fixture worker did not stop")

    def test_cancel_before_headers(self):
        self.exercise("cancel-before-headers", cancel=True)

    def test_cancel_after_delta(self):
        self.exercise("cancel-after-delta", cancel=True)

    def test_no_cancel_is_not_disconnect(self):
        self.exercise("no-cancel-control", cancel=False)


if __name__ == "__main__":
    unittest.main(verbosity=2)
