"""Development-only OpenAI-compatible HTTP fixture; NOT a NODES provider.

Only synthetic data; IPv4 loopback and OS-assigned ports, no credentials,
external calls, dependencies, graph edits, or model inference.
"""
import argparse
from contextlib import contextmanager
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import socket
import threading
import unittest

MODELS = ("fixture-small", "fixture-large")
TEXT = "設計 fixture"
CASES = (
    "normal", "stream", "malformed-json", "wrong-shape", "bad-sse",
    "truncated-sse", "http-error", "timeout-headers", "timeout-stream",
    "refused", "cancel-stream",
)
STREAM_CASES = {"stream", "bad-sse", "truncated-sse", "timeout-stream", "cancel-stream"}
MAX_BODY = 65536


def encode(value):
    return json.dumps(value, ensure_ascii=False).encode("utf-8")


def event(content):
    return b"data: " + encode({
        "id": "fixture", "object": "chat.completion.chunk",
        "choices": [{"index": 0, "delta": content, "finish_reason": None}],
    }) + b"\r\n\r\n"


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(2)

    def log_message(self, *_args):
        # Never log request contents, headers or credentials.
        pass

    def reply(self, status, body, content_type="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def error_json(self, status, code):
        self.reply(status, encode({"error": {"code": code}}))

    def do_GET(self):
        if self.path != "/v1/models":
            self.error_json(404, "unknown_path")
            return
        self.reply(200, encode({
            "object": "list",
            "data": [{"id": m, "object": "model"} for m in MODELS],
        }))

    def do_POST(self):
        try:
            self.complete()
        except (OSError, ConnectionError):
            # The timeout/disconnect fixtures intentionally lose the client.
            self.close_connection = True

    def complete(self):
        if self.path != "/v1/chat/completions":
            self.error_json(404, "unknown_path")
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_BODY:
                self.error_json(413, "invalid_length")
                return
            body = json.loads(self.rfile.read(length))
        except (ValueError, UnicodeError):
            self.error_json(400, "invalid_json")
            return
        if not isinstance(body, dict):
            self.error_json(400, "invalid_request")
            return
        model = body.get("model")
        if model not in MODELS:
            self.error_json(404, "unknown_model")
            return
        messages = body.get("messages")
        if (not isinstance(messages, list) or not messages
                or not all(isinstance(m, dict) and isinstance(m.get("role"), str)
                           and isinstance(m.get("content"), str) for m in messages)):
            self.error_json(400, "invalid_messages")
            return
        stream = body.get("stream", False)
        case = self.server.case
        if type(stream) is not bool or stream != (case in STREAM_CASES):
            self.error_json(400, "unexpected_stream")
            return
        if case == "timeout-headers":
            self.server.stop.wait(1.5)
        if case == "http-error":
            self.error_json(503, "fixture_unavailable")
            return
        if case == "malformed-json":
            self.reply(200, b'{"choices": [')
            return
        if case == "wrong-shape":
            self.reply(200, encode({"choices": []}))
            return
        if stream:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(event({"role": "assistant"}))
            self.wfile.flush()
            if case == "cancel-stream":
                # Hold completion until the reference client closes. Observe
                # EOF or reset, not a timeout or a completed model response.
                try:
                    closed = self.connection.recv(1) == b""
                except ConnectionResetError:
                    closed = True
                if closed:
                    self.server.disconnected.set()
                return
            if case == "timeout-stream":
                self.server.stop.wait(1.5)
            if case == "bad-sse":
                self.wfile.write(b"data: {not-json}\r\n\r\n")
                return
            # Separate writes, including within a UTF-8 code point; TCP is
            # free to coalesce them. Clients must not assume read boundaries.
            chunk = event({"content": TEXT[:2]})
            cut = chunk.index(TEXT[0].encode("utf-8")) + 1
            self.wfile.write(chunk[:cut])
            self.wfile.flush()
            self.wfile.write(chunk[cut:])
            self.wfile.write(event({"content": TEXT[2:]}))
            if case != "truncated-sse":
                self.wfile.write(b'data: {"choices":[{"index":0,"delta":{},'
                                 b'"finish_reason":"stop"}]}\r\n\r\n')
                self.wfile.write(b"data: [DONE]\r\n\r\n")
            self.wfile.flush()
            return
        self.reply(200, encode({
            "id": "fixture", "object": "chat.completion", "model": model,
            "choices": [{"index": 0, "message": {"role": "assistant",
                        "content": TEXT}, "finish_reason": "stop"}],
        }))


class MockServer(ThreadingHTTPServer):
    daemon_threads = True


@contextmanager
def running(case, disconnected=None):
    if case == "refused":
        # Reserve the port without listening to avoid a port-reuse race.
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
            sock.bind(("127.0.0.1", 0))
            yield sock.getsockname()[1]
        return
    with MockServer(("127.0.0.1", 0), Handler) as server:
        server.case = case
        server.stop = threading.Event()
        server.disconnected = disconnected if disconnected is not None else threading.Event()
        worker = threading.Thread(target=server.serve_forever,
                                  kwargs={"poll_interval": 0.02}, daemon=True)
        worker.start()
        try:
            yield server.server_port
        finally:
            server.stop.set()
            server.shutdown()
            worker.join(timeout=2)
            if worker.is_alive():
                raise RuntimeError("fixture worker did not stop")


@contextmanager
def client(case, timeout=2, host="127.0.0.1"):
    with running(case) as port:
        conn = http.client.HTTPConnection(host, port, timeout=timeout)
        try:
            yield conn
        finally:
            conn.close()


def post(conn, model=MODELS[1], stream=False, path="/v1/chat/completions"):
    conn.request("POST", path, encode({
        "model": model, "messages": [{"role": "user", "content": "synthetic"}],
        "stream": stream,
    }), {"Content-Type": "application/json"})
    return conn.getresponse()


def sse_data(response):
    # Reference fixture reader, not the product client or a general SSE parser.
    for line in response:
        if line.startswith(b"data: "):
            yield line[6:].strip()


class FixtureTests(unittest.TestCase):
    def test_localhost_model_list_and_selection(self):
        with client("normal", host="localhost") as conn:
            conn.request("GET", "/v1/models")
            response = conn.getresponse()
            self.assertEqual(response.status, 200)
            self.assertEqual([m["id"] for m in json.load(response)["data"]], list(MODELS))
            for model in MODELS:
                response = post(conn, model=model)
                self.assertEqual(response.status, 200)
                value = json.load(response)
                self.assertEqual(value["model"], model)
                self.assertEqual(value["choices"][0]["message"]["content"], TEXT)

    def test_wrong_model_and_path(self):
        with client("normal") as conn:
            response = post(conn, model="does-not-exist")
            self.assertEqual(response.status, 404)
            self.assertEqual(json.load(response)["error"]["code"], "unknown_model")
            response = post(conn, path="/v1/v1/chat/completions")
            self.assertEqual(response.status, 404)
            self.assertEqual(json.load(response)["error"]["code"], "unknown_path")

    def test_bad_request_and_stream_mode(self):
        with client("normal") as conn:
            conn.request("POST", "/v1/chat/completions", b"{")
            response = conn.getresponse()
            self.assertEqual(response.status, 400)
            self.assertEqual(json.load(response)["error"]["code"], "invalid_json")
            response = post(conn, stream=True)
            self.assertEqual(response.status, 400)
            self.assertEqual(json.load(response)["error"]["code"], "unexpected_stream")

    def test_stream_order_and_end(self):
        with client("stream") as conn:
            response = post(conn, stream=True)
            self.assertEqual(response.status, 200)
            self.assertEqual(response.getheader("Content-Type"), "text/event-stream")
            frames = list(sse_data(response))
            self.assertEqual(frames[-1], b"[DONE]")
            choices = [json.loads(x)["choices"][0] for x in frames[:-1]]
            self.assertEqual(choices[0]["delta"], {"role": "assistant"})
            self.assertEqual("".join(x["delta"].get("content", "") for x in choices), TEXT)
            self.assertEqual(choices[-1]["finish_reason"], "stop")

    def test_malformed_response(self):
        with client("malformed-json") as conn:
            response = post(conn)
            self.assertEqual(response.status, 200)
            with self.assertRaises(json.JSONDecodeError):
                json.load(response)

    def test_wrong_shape_response(self):
        with client("wrong-shape") as conn:
            response = post(conn)
            self.assertEqual(response.status, 200)
            self.assertEqual(json.load(response), {"choices": []})

    def test_invalid_sse_frame(self):
        with client("bad-sse") as conn:
            frames = list(sse_data(post(conn, stream=True)))
            self.assertEqual(len(frames), 2)
            with self.assertRaises(json.JSONDecodeError):
                json.loads(frames[1])
            self.assertNotIn(b"[DONE]", frames)

    def test_truncated_stream(self):
        with client("truncated-sse") as conn:
            frames = list(sse_data(post(conn, stream=True)))
            self.assertEqual(len(frames), 3)
            self.assertNotIn(b"[DONE]", frames)
            self.assertTrue(all(json.loads(x)["choices"][0]["finish_reason"] is None
                                for x in frames))

    def test_http_status(self):
        with client("http-error") as conn:
            response = post(conn)
            self.assertEqual(response.status, 503)
            self.assertEqual(json.load(response)["error"]["code"], "fixture_unavailable")

    def test_timeout_before_headers(self):
        with client("timeout-headers", timeout=0.25) as conn:
            with self.assertRaises(TimeoutError):
                post(conn)

    def test_timeout_after_first_stream_frame(self):
        with client("timeout-stream", timeout=0.25) as conn:
            response = post(conn, stream=True)
            self.assertEqual(response.status, 200)
            frames = sse_data(response)
            self.assertEqual(json.loads(next(frames))["choices"][0]["delta"],
                             {"role": "assistant"})
            with self.assertRaises(TimeoutError):
                next(frames)

    def test_unreachable(self):
        with client("refused", timeout=0.25) as conn:
            # Windows may time out rather than refuse an exclusively bound,
            # non-listening port. Check the connection stage, not a read.
            with self.assertRaises((ConnectionRefusedError, TimeoutError)):
                conn.connect()

    def test_fixture_settings_roundtrip(self):
        from urllib.parse import urlsplit

        with running("normal") as port:
            settings = json.loads(encode(fixture_settings("normal", port)))
            self.assertEqual(set(settings), {"base_url", "case", "models"})
            self.assertEqual(settings["case"], "normal")
            self.assertEqual(settings["models"], list(MODELS))
            url = urlsplit(settings["base_url"])
            self.assertEqual((url.scheme, url.hostname, url.port, url.path),
                             ("http", "127.0.0.1", port, "/v1"))
            conn = http.client.HTTPConnection(url.hostname, url.port, timeout=2)
            try:
                conn.request("GET", url.path + "/models")
                response = conn.getresponse()
                self.assertEqual(response.status, 200)
                self.assertEqual([m["id"] for m in json.load(response)["data"]],
                                 settings["models"])
                response = post(conn, model=settings["models"][0],
                                path=url.path + "/chat/completions")
                self.assertEqual(response.status, 200)
                self.assertEqual(json.load(response)["model"], settings["models"][0])
            finally:
                conn.close()

    def test_client_closes_incomplete_stream(self):
        disconnected = threading.Event()
        with running("cancel-stream", disconnected=disconnected) as port:
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
            try:
                response = post(conn, stream=True)
                self.assertEqual(response.status, 200)
                try:
                    frame = next(sse_data(response))
                    self.assertEqual(json.loads(frame)["choices"][0]["delta"],
                                     {"role": "assistant"})
                    self.assertFalse(disconnected.is_set())
                finally:
                    response.close()
            finally:
                conn.close()
            self.assertTrue(disconnected.wait(3), "fixture did not observe client close")
            # The server stays usable after the cancelled reference request.
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
            try:
                conn.request("GET", "/v1/models")
                response = conn.getresponse()
                self.assertEqual(response.status, 200)
                self.assertEqual([m["id"] for m in json.load(response)["data"]], list(MODELS))
            finally:
                conn.close()


def fixture_settings(case, port):
    # The fixture startup receipt, not a NODES product configuration schema.
    return {"base_url": f"http://127.0.0.1:{port}/v1",
            "case": case, "models": MODELS}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serve", choices=CASES)
    args = parser.parse_args()
    if args.serve is None:
        unittest.main(argv=[__file__], verbosity=2)
        return
    try:
        with running(args.serve) as port:
            print(json.dumps(fixture_settings(args.serve, port)), flush=True)
            threading.Event().wait()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
