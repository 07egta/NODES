"""Test the production --startup-check supervisor, not a replacement fallback loop."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest

HEADER = "NODES startup check; each attempt limited to 30 seconds"
NO_MODE = "no mode passed; headless nodes-cli may still work"
ERROR = "Neither requested graphics mode passed the startup probe."
START = {"preferred": "starting: glow / hardware preferred",
         "software": "starting: glow / software requested"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def inspect(report, exit_code, headless=False):
    lines = (report / "summary.txt").read_text(encoding="utf-8").splitlines()
    require(len(lines) in (3, 4) and lines[0] == HEADER, "invalid summary envelope")
    require(lines[1].startswith("preferred: "), "preferred must be first")
    attempts = ["preferred"] if len(lines) == 3 else ["preferred", "software"]
    if len(attempts) == 2:
        require(lines[2].startswith("software: "), "software must follow preferred")
    passed = []
    for index, mode in enumerate(attempts, 1):
        detail = lines[index].split(": ", 1)[1]
        log = report / (mode + ".log")
        evidence = log.read_text(encoding="utf-8").splitlines() if log.is_file() else []
        if evidence:
            require(evidence[0] == START[mode], "wrong requested graphics mode")
        if detail.endswith("; rendered frame verified=true"):
            require("app-created" in evidence and "frame-rendered" in evidence,
                    "claimed success without exact application/frame markers")
            require(evidence.index("app-created") < evidence.index("frame-rendered"),
                    "frame recorded before app creation")
            passed.append(mode)
        else:
            require(detail.endswith("; rendered frame verified=false") or
                    detail.startswith("could not complete probe: ") or
                    detail == "timed out (30 seconds)", "unrecognized failure evidence")
        if headless:
            require(evidence and "frame-rendered" not in evidence,
                    "headless negative control did not enter probe or unexpectedly rendered")
    if passed:
        require(passed == [attempts[-1]], "fallback after successful preferred attempt")
        require(exit_code == 0 and lines[-1] == "recommended mode: " + passed[0],
                "success disagrees with exit code or recommendation")
    else:
        require(len(attempts) == 2 and exit_code == 1 and lines[-1] == NO_MODE,
                "both-mode failure must be reported and exit 1")
    if len(attempts) == 1:
        require(not (report / "software.log").exists() and
                not (report / "software-profile").exists(), "unexpected software retry")
    require(not headless or not passed, "negative control passed unexpectedly")
    return {"attempted": attempts, "recommended_request": passed[0] if passed else None,
            "gui_frame_verified": bool(passed), "exit_code": exit_code}



def inspect_cpu_vector(report, exit_code):
    """Only the real CPU-only CLI receipt demonstrates this bounded function."""
    require(exit_code == 0 and report.get("ok") is True, "CPU CLI command failed")
    result = report.get("result")
    require(isinstance(result, dict), "missing CLI result")
    require(result.get("requested_mode") == "cpu" and result.get("backend") == "cpu",
            "unexpected CPU-only backend")
    require("fallback" in result and result["fallback"] is None and
            "adapter" in result and result["adapter"] is None,
            "CPU-only receipt must not claim GPU selection or fallback")
    require(result.get("values") == [[5.0, 0.0, 0.5], [-1.0, 2.0, 6.0]],
            "CPU vector result disagrees with exact fixture")
    return True


def verify_cpu_cli(cli, output, env):
    request = output / "cpu-vector.json"
    request.write_text(json.dumps({"lhs": [[1, -2, 0.25], [-3, 1, 2]],
                                   "rhs": [[4, 2, 0.25], [2, 1, 4]]}) + "\n",
                       encoding="utf-8")
    with (output / "cli-stdout.json").open("wb") as stdout, \
            (output / "cli-stderr.txt").open("wb") as stderr:
        result = subprocess.run([str(cli), "vector-add", str(request), "cpu"],
                                cwd=output, env=env, stdout=stdout, stderr=stderr,
                                timeout=30, check=False)
    report = json.loads((output / "cli-stdout.json").read_text(encoding="utf-8"))
    return inspect_cpu_vector(report, result.returncode)


def verify_ordinary_headless_launch(exe, output, env):
    """Ordinary launch must report failure, not claim a supervisor retry."""
    profile = output / "ordinary-profile"
    profile.mkdir()
    isolated = dict(env, LOCALAPPDATA=str(profile), XDG_DATA_HOME=str(profile))
    with (output / "ordinary-stdout.txt").open("wb") as stdout, \
            (output / "ordinary-stderr.txt").open("wb") as stderr:
        result = subprocess.run([str(exe)], cwd=output, env=isolated,
                                stdout=stdout, stderr=stderr, timeout=30, check=False)
    require(result.returncode == 1, "ordinary headless GUI must fail with exit 1")
    log = (profile / "morphlet" / "startup-error.log").read_text(encoding="utf-8")
    require("Glow startup/runtime error (software requested=false)" in log,
            "ordinary launch did not report preferred-mode failure")
    require("software requested=true" not in log, "ordinary launch claimed software retry")
    return True


def run(exe, cli, output, headless):
    require(not headless or sys.platform.startswith("linux"), "headless control is Linux-only")
    output.mkdir(exist_ok=False)
    profile = output / "parent-profile"
    profile.mkdir()
    env = dict(os.environ, LOCALAPPDATA=str(profile), XDG_DATA_HOME=str(profile))
    if headless:
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY"):
            env.pop(key, None)
    report = output / "probe report"
    with (output / "stdout.txt").open("wb") as stdout, (output / "stderr.txt").open("wb") as stderr:
        process = subprocess.Popen([str(exe), "--startup-check", str(report)], cwd=output,
                                   env=env, stdout=stdout, stderr=stderr,
                                   start_new_session=(os.name != "nt"))
        try:
            code = process.wait(timeout=90)
        except subprocess.TimeoutExpired:
            if os.name == "nt":
                subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"],
                               capture_output=True, timeout=15, check=False)
            else:
                os.killpg(process.pid, signal.SIGKILL)
            process.wait(timeout=15)
            raise RuntimeError("supervisor exceeded outer watchdog; no success claim")
    receipt = inspect(report, code, headless)
    if not receipt["gui_frame_verified"]:
        log = profile / ("NODES" if os.name == "nt" else "morphlet") / "startup-error.log"
        require(ERROR in log.read_text(encoding="utf-8"), "missing parent startup diagnostic")
    with exe.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    receipt.update(executable_sha256=digest,
                   linux_no_display_control=headless, physical_gpu_verified=False,
                   actual_renderer_backend_verified=False)
    receipt["cpu_cli_vector_verified"] = verify_cpu_cli(cli, output, env)
    with cli.open("rb") as binary:
        receipt["cli_sha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    receipt["ordinary_headless_failure_verified"] = (
        verify_ordinary_headless_launch(exe, output, env) if headless else None
    )
    (output / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(receipt, indent=2))


class OracleTests(unittest.TestCase):
    def fixture(self, root, preferred, software=None, marker=True):
        lines = [HEADER]
        for mode, result in (("preferred", preferred), ("software", software)):
            if result is None:
                continue
            evidence = START[mode] + "\napp-created\n"
            if result:
                evidence += "frame-rendered\n" if marker else "error: frame-rendered\n"
            (root / (mode + ".log")).write_text(evidence, encoding="utf-8")
            lines.append(f"{mode}: exit status; rendered frame verified={str(result).lower()}")
        lines.append("recommended mode: " + ("preferred" if preferred else "software")
                     if preferred or software else NO_MODE)
        (root / "summary.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")

    def test_cpu_vector_receipt(self):
        report = {"ok": True, "result": {"requested_mode": "cpu", "backend": "cpu",
                  "fallback": None, "adapter": None,
                  "values": [[5.0, 0.0, 0.5], [-1.0, 2.0, 6.0]]}}
        self.assertTrue(inspect_cpu_vector(report, 0))
        with self.assertRaises(ValueError):
            inspect_cpu_vector(report, 1)
        for key, value in (("backend", "wgpu_verified"), ("fallback", "unavailable"),
                           ("adapter", {}), ("values", [[0, 0, 0]])):
            with self.subTest(key=key), self.assertRaises(ValueError):
                inspect_cpu_vector({"ok": True, "result": dict(report["result"], **{key: value})}, 0)

    def test_receipts(self):
        for preferred, software, code, expected in ((True, None, 0, "preferred"),
                                                     (False, True, 0, "software"),
                                                     (False, False, 1, None)):
            with self.subTest(expected=expected), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                self.fixture(root, preferred, software)
                self.assertEqual(inspect(root, code)["recommended_request"], expected)
                with self.assertRaises(ValueError):
                    inspect(root, 1 - code)

    def test_headless_negative_control_requires_both_children(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.fixture(root, False, False)
            self.assertFalse(inspect(root, 1, headless=True)["gui_frame_verified"])
            (root / "software.log").unlink()
            with self.assertRaises(ValueError):
                inspect(root, 1, headless=True)

    def test_reject_substring_and_post_success_retry(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.fixture(root, True, marker=False)
            with self.assertRaises(ValueError):
                inspect(root, 0)
            self.fixture(root, True, True)
            with self.assertRaises(ValueError):
                inspect(root, 0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path)
    parser.add_argument("--cli", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--headless", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        unittest.main(argv=[sys.argv[0]])
    else:
        if args.exe is None or args.cli is None or args.output is None:
            parser.error("--exe, --cli and --output are required")
        run(args.exe.resolve(strict=True), args.cli.resolve(strict=True),
            args.output.resolve(), args.headless)
