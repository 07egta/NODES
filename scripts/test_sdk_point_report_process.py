"""Black-box, one-message process boundary tests for the Point Report example.

Run with Python 3 and the path to the already built SDK example executable.
No third-party Python packages, no host implementation, and no SDK mutation.
"""

import copy
import json
from pathlib import Path
import subprocess
import sys
import unittest

MAX_BYTES = 1024 * 1024
EXECUTABLE = None

REQUEST = {
    "call": {
        "protocol": {"major": 1, "minor": 0},
        "plugin_id": "example.point-report",
        "release": {"major": 1, "minor": 0, "patch": 0},
        "node_id": "point_report",
        "request_id": 0,
    },
    "inputs": [
        {"key": "point", "value": {
            "access": "item", "data": {"type": "point", "value": [2, -7, 9]},
        }},
        {"key": "datum", "value": {
            "access": "item", "data": {"type": "number", "value": 4},
        }},
    ],
}


def encode(value):
    return json.dumps(value, allow_nan=False, separators=(",", ":")).encode("utf-8")


class PointReportProcess(unittest.TestCase):
    def invoke(self, data=b"", args=()):
        return subprocess.run(
            [str(EXECUTABLE), *args], input=data, capture_output=True,
            timeout=15, check=False,
        )

    def read_reply(self, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, b"")
        self.assertTrue(result.stdout.endswith(b"\n"), result.stdout)
        self.assertEqual(len(result.stdout.splitlines()), 1, result.stdout)
        return json.loads(result.stdout)

    def assert_rejected(self, result):
        # A request that cannot be decoded/validated has no correlated reply.
        # Do not depend on the implementation's unstable Rust Debug formatting.
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"", "invalid request published stdout")
        self.assertTrue(result.stderr, "missing process diagnostic")

    def assert_good(self, result, request):
        reply = self.read_reply(result)
        self.assertEqual(reply, {
            "call": request["call"],
            "outcome": {"status": "ok", "data": [
                {"key": "height_delta", "value": {
                    "access": "item", "data": {"type": "number", "value": 5},
                }},
                {"key": "projected", "value": {
                    "access": "item", "data": {"type": "point", "value": [2, -7, 4]},
                }},
                {"key": "coordinates", "value": {
                    "access": "list", "data": [
                        {"type": "number", "value": 2},
                        {"type": "number", "value": -7},
                        {"type": "number", "value": 9},
                    ],
                }},
            ]},
        })

    def test_unframed_or_invalid_bytes_have_no_reply(self):
        raw = encode(REQUEST)
        for label, data in (
            ("empty", b""),
            ("truncated", raw[:-1]),
            ("invalid utf8", b"\xff"),
            ("two messages", raw + b"\n" + raw),
            ("trailing garbage", raw + b"x"),
        ):
            with self.subTest(label=label):
                self.assert_rejected(self.invoke(data))

    def test_invalid_identity_or_port_data_have_no_reply(self):
        for field, value in (
            ("plugin_id", "example.not-point-report"),
            ("release", {"major": 1, "minor": 0, "patch": 1}),
            ("node_id", "not_registered"),
            ("protocol", {"major": 2, "minor": 0}),
            ("request_id", 2**32),
        ):
            with self.subTest(field=field):
                request = copy.deepcopy(REQUEST)
                request["call"][field] = value
                self.assert_rejected(self.invoke(encode(request)))

        for label, change in (
            ("unknown field", lambda r: r.update({"extra": 1})),
            ("missing port", lambda r: r["inputs"].pop()),
            ("reordered ports", lambda r: r["inputs"].reverse()),
            ("text atom", lambda r: r["inputs"][1]["value"].update({
                "data": {"type": "string", "value": "4"},
            })),
            ("wrong access", lambda r: r["inputs"][1].update({
                "value": {"access": "list", "data": [{"type": "number", "value": 4}]},
            })),
        ):
            with self.subTest(label=label):
                request = copy.deepcopy(REQUEST)
                change(request)
                self.assert_rejected(self.invoke(encode(request)))

    def test_message_byte_limit_includes_whitespace(self):
        raw = encode(REQUEST)
        self.assertLess(len(raw), MAX_BYTES)
        exactly = raw + b" " * (MAX_BYTES - len(raw))
        self.assertEqual(len(exactly), MAX_BYTES)
        self.assert_good(self.invoke(exactly), REQUEST)
        self.assert_rejected(self.invoke(exactly + b" "))

    def test_overflow_is_correlated_error_not_process_failure(self):
        request = copy.deepcopy(REQUEST)
        request["call"]["request_id"] = 2**32 - 1
        request["inputs"][0]["value"]["data"]["value"][2] = sys.float_info.max
        request["inputs"][1]["value"]["data"]["value"] = -sys.float_info.max
        reply = self.read_reply(self.invoke(encode(request)))
        self.assertEqual(set(reply), {"call", "outcome"})
        self.assertEqual(reply["call"], request["call"])
        self.assertEqual(set(reply["outcome"]), {"status", "data"})
        self.assertEqual(reply["outcome"]["status"], "error")
        error = reply["outcome"]["data"]
        self.assertEqual(set(error), {"code", "message"})
        self.assertEqual(error["code"], "evaluation_failed")
        self.assertIsInstance(error["message"], str)
        self.assertTrue(error["message"].strip())
        self.assertLessEqual(len(error["message"].encode("utf-8")), 1024)

        # Each invocation is a fresh process, not a persistent-host recovery test.
        self.assert_good(self.invoke(encode(REQUEST)), REQUEST)

    def test_unknown_or_extra_argument_has_no_reply(self):
        for args in (("--not-a-mode",), ("--manifest", "--manifest")):
            with self.subTest(args=args):
                self.assert_rejected(self.invoke(args=args))

    def test_request_id_upper_bound_is_preserved_on_success(self):
        request = copy.deepcopy(REQUEST)
        request["call"]["request_id"] = 2**32 - 1
        self.assert_good(self.invoke(encode(request)), request)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: python test_sdk_point_report_process.py EXECUTABLE")
    EXECUTABLE = Path(sys.argv.pop()).resolve(strict=True)
    unittest.main(verbosity=2)
