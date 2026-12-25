"""Stock Windows GUI lifecycle smoke. No diagnostic flags or forced-close pass."""
import argparse
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
import unittest

TITLE = "NODES3D \u00b7 Geometry Studio"


def snapshot(local):
    folder = local / "NODES"
    return {
        "directory": folder.is_dir(),
        "exists": folder.exists(),
        "settings": (folder / "settings.txt").exists(),
        "startup_error": (folder / "startup-error.log").exists(),
        "entries": sorted(p.name for p in folder.iterdir()) if folder.is_dir() else [],
    }


def errors(r):
    failures = []
    before = r["before"]
    if before["exists"] != r["precreated"] or before["entries"]:
        failures.append("profile was not initially empty")
    for phase in ("before", "at_window", "after"):
        state = r.get(phase)
        if state is None:
            failures.append("missing " + phase + " snapshot")
        elif (state["exists"] and not state["directory"]) or state["settings"] or state["startup_error"] or any(
            "recovery" in name.lower() for name in state["entries"]
        ):
            failures.append("unexpected profile state at " + phase)
    if r["precreated"] and r.get("after") and not r["after"]["directory"]:
        failures.append("existing directory removed")
    if not r.get("visible") or not r.get("responsive"):
        failures.append("visible, responsive root window not observed")
    if not r.get("close_posted") or r.get("exit_code") != 0 or r.get("forced_cleanup"):
        failures.append("normal OS close and exit 0 not established")
    if r.get("error"):
        failures.append(r["error"])
    return failures


class NativeWindow:
    def __init__(self):
        self.u = ctypes.WinDLL("user32", use_last_error=True)
        self.cb = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        for name, args, result in (
            ("EnumWindows", [self.cb, wintypes.LPARAM], wintypes.BOOL),
            ("GetWindowThreadProcessId", [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)], wintypes.DWORD),
            ("IsWindowVisible", [wintypes.HWND], wintypes.BOOL),
            ("GetWindowTextW", [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int], ctypes.c_int),
            ("GetClientRect", [wintypes.HWND, ctypes.POINTER(wintypes.RECT)], wintypes.BOOL),
            ("SendMessageTimeoutW", [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM,
                                     wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)], wintypes.LPARAM),
            ("PostMessageW", [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM], wintypes.BOOL),
        ):
            f = getattr(self.u, name)
            f.argtypes, f.restype = args, result

    def matches(self, hwnd, pid):
        owner = wintypes.DWORD()
        title = ctypes.create_unicode_buffer(256)
        rect = wintypes.RECT()
        return bool(
            self.u.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
            and owner.value == pid
            and self.u.IsWindowVisible(hwnd)
            and self.u.GetWindowTextW(hwnd, title, len(title))
            and title.value == TITLE
            and self.u.GetClientRect(hwnd, ctypes.byref(rect))
            and rect.right > rect.left and rect.bottom > rect.top
        )

    def find(self, pid):
        found = []

        @self.cb
        def visit(hwnd, _):
            if self.matches(hwnd, pid):
                found.append(hwnd)
            return True

        if not self.u.EnumWindows(visit, 0):
            raise ctypes.WinError(ctypes.get_last_error())
        return found[0] if len(found) == 1 else None

    def responds(self, hwnd):
        result = ctypes.c_size_t()
        # WM_NULL, bounded; this is message-loop response, not frame/input proof.
        return bool(self.u.SendMessageTimeoutW(hwnd, 0, 0, 0, 3, 1000, ctypes.byref(result)))

    def close(self, hwnd, pid):
        # Re-check PID/title immediately before requesting ordinary OS close.
        return self.matches(hwnd, pid) and bool(self.u.PostMessageW(hwnd, 0x0010, 0, 0))


def run_case(exe, output, precreated, native, timeout):
    output.mkdir()
    local = output / "Local"
    roaming = output / "Roaming"
    cwd = output / "work"
    for path in (local, roaming, cwd):
        path.mkdir()
    if precreated:
        (local / "NODES").mkdir()
    r = dict(precreated=precreated, before=snapshot(local), visible=False,
             responsive=False, close_posted=False, forced_cleanup=False,
             exit_code=None, error=None)
    env = dict(os.environ, LOCALAPPDATA=str(local), APPDATA=str(roaming),
               XDG_DATA_HOME=str(local))
    p = None
    started = time.monotonic()
    with (output / "stdout.log").open("wb") as stdout, (output / "stderr.log").open("wb") as stderr:
        try:
            p = subprocess.Popen([str(exe)], cwd=cwd, env=env, stdout=stdout, stderr=stderr)
            r["pid"] = p.pid
            deadline = started + timeout
            while time.monotonic() < deadline:
                if p.poll() is not None:
                    raise RuntimeError("process exited before native close")
                hwnd = native.find(p.pid)
                if hwnd:
                    r["visible"] = True
                    if native.responds(hwnd):
                        # Give the event loop time to process normal startup.
                        time.sleep(0.5)
                        if p.poll() is None and native.matches(hwnd, p.pid) and native.responds(hwnd):
                            r["responsive"] = True
                            r["at_window"] = snapshot(local)
                            break
                time.sleep(0.05)
            else:
                raise RuntimeError("no responsive main window before timeout")
            if p.poll() is not None:
                raise RuntimeError("process exited before close request")
            r["close_posted"] = native.close(hwnd, p.pid)
            if not r["close_posted"]:
                raise RuntimeError("WM_CLOSE was not posted to the owned main window")
            r["exit_code"] = p.wait(timeout=timeout)
        except Exception as exc:
            r["error"] = repr(exc)
        finally:
            if p is not None:
                if p.poll() is None:
                    r["forced_cleanup"] = True
                    try:
                        p.kill()
                        p.wait(timeout=5)
                    except Exception as exc:
                        r["error"] = (r["error"] or "") + "; cleanup: " + repr(exc)
                r["exit_code"] = p.poll()
            r["after"] = snapshot(local)
            r["elapsed_seconds"] = round(time.monotonic() - started, 3)
            r["failures"] = errors(r)
            (output / "case.json").write_text(json.dumps(r, indent=2), encoding="utf-8")
    return r


class ReceiptTests(unittest.TestCase):
    def valid(self, precreated=False):
        state = dict(directory=precreated, exists=precreated, settings=False,
                     startup_error=False, entries=[])
        return dict(precreated=precreated, before=dict(state), at_window=dict(state),
                    after=dict(state), visible=True, responsive=True, close_posted=True,
                    forced_cleanup=False, exit_code=0, error=None)

    def test_both_initial_directory_states(self):
        for precreated in (False, True):
            self.assertEqual(errors(self.valid(precreated)), [])

    def test_never_credit_kill_or_early_exit(self):
        for field, value in (("forced_cleanup", True), ("close_posted", False),
                             ("exit_code", 1), ("exit_code", None), ("visible", False),
                             ("responsive", False), ("error", "timeout")):
            with self.subTest(field=field):
                r = self.valid()
                r[field] = value
                self.assertTrue(errors(r))

    def test_missing_snapshot_or_unexpected_settings_or_error(self):
        for field in ("settings", "startup_error"):
            r = self.valid()
            r["after"][field] = True
            self.assertTrue(errors(r))
        r = self.valid()
        del r["at_window"]
        self.assertTrue(errors(r))
        r = self.valid()
        r["after"]["entries"] = ["recovery.morph"]
        self.assertTrue(errors(r))
        r = self.valid(True)
        r["after"]["directory"] = r["after"]["exists"] = False
        self.assertTrue(errors(r))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--exe", type=Path)
    ap.add_argument("--output", type=Path)
    ap.add_argument("--source-sha")
    ap.add_argument("--timeout", type=int, default=30)
    args = ap.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner().run(
            unittest.defaultTestLoader.loadTestsFromTestCase(ReceiptTests)
        ).wasSuccessful() else 1
    if os.name != "nt":
        ap.error("native lifecycle requires Windows; no native pass on other systems")
    if not args.exe or not args.output or not re.fullmatch("[0-9a-f]{40}", args.source_sha or ""):
        ap.error("provide --exe, new --output directory, full --source-sha")
    if not 5 <= args.timeout <= 120:
        ap.error("--timeout must be 5..120 seconds")
    exe = args.exe.resolve(strict=True)
    if not exe.is_file() or exe.name.lower() not in ("nodes3d.exe", "nodes.exe"):
        ap.error("expected NODES3D.exe")
    output = args.output.resolve()
    output.mkdir(parents=False, exist_ok=False)
    native = NativeWindow()
    with exe.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    cases = [run_case(exe, output / name, precreated, native, args.timeout)
             for name, precreated in (("missing-profile", False), ("empty-profile", True))]
    summary = dict(source_sha=args.source_sha, executable_sha256=digest,
                   os=platform.platform(), executable=str(exe), cases=cases,
                   clean_os_verified=False, physical_gpu_verified=False,
                   presented_frame_verified=False, interactive_input_verified=False,
                   pass_native_lifecycle=all(not r["failures"] for r in cases))
    (output / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return 0 if summary["pass_native_lifecycle"] else 1


if __name__ == "__main__":
    sys.exit(main())
