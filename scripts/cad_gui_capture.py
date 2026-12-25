#!/usr/bin/env python3
"""Operator-assisted Windows client-area screenshots and action receipts (#1068/#208).
No GUI automation, no benchmark, no acceptance verdict. Python 3.11+, stdlib only.
"""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import struct
import sys
import tempfile
import time
import unittest
import zlib
from datetime import datetime, timezone

STAGES = (
    "startup", "box_create", "box_edit", "surface_create", "surface_edit",
    "part_hole", "part_fillet", "selection_layers", "history", "save_reload",
    "export", "node_reference", "bake", "ai_same_session",
    "mixed_save_reload", "mixed_export", "ui_tutorial", "ui_reroute",
    "ui_context", "ui_wire", "ui_gallery", "ui_align",
)
MAX_PIXELS = 16_777_216
MAX_RECEIPTS = 1000
SIGNATURE = b"\x89PNG\r\n\x1a\n"
FULL_SHA = re.compile(r"[0-9a-f]{40}")
HASH = re.compile(r"[0-9a-f]{64}")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def utc():
    return datetime.now(timezone.utc).isoformat()


def sha256(path):
    require(path.is_file(), "not a regular file")
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_json(path, value):
    # A receipt is written last; incomplete record directories are errors.
    with path.open("x", encoding="utf-8") as f:
        json.dump(value, f, ensure_ascii=False, indent=2, allow_nan=False)
        f.write("\n")


def read_json(path):
    require(path.is_file() and not path.is_symlink(), "missing or linked JSON")
    with path.open("rb") as f:
        data = f.read(65537)
    require(len(data) <= 65536, "JSON exceeds receipt limit")
    def unique(items):
        out = {}
        for key, value in items:
            require(key not in out, "duplicate JSON key")
            out[key] = value
        return out
    return json.loads(data, object_pairs_hook=unique)


def text_ok(value):
    return isinstance(value, str) and 0 < len(value.strip()) <= 2000


def init(root, source_sha, exe, build_info):
    require(FULL_SHA.fullmatch(source_sha), "full lowercase source SHA required")
    require(exe.name.lower() in ("nodes3d.exe", "nodes.exe"), "select the tested NODES3D.exe")
    require(build_info.is_file() and build_info.stat().st_size <= 65536, "invalid BUILD-INFO")
    lines = build_info.read_text(encoding="utf-8-sig").splitlines()
    require("Commit: " + source_sha in [line.strip() for line in lines], "BUILD-INFO SHA mismatch")
    session = {"schema": 1, "source_sha": source_sha, "created_utc": utc(),
               "exe_sha256": sha256(exe), "build_info_sha256": sha256(build_info),
               "host": platform.system(), "scope": "operator_assisted_capture_not_acceptance"}
    root.mkdir(parents=True, exist_ok=False)
    write_json(root / "session.json", session)


def session(root):
    s = read_json(root / "session.json")
    require(s["schema"] == 1 and FULL_SHA.fullmatch(s["source_sha"])
            and HASH.fullmatch(s["exe_sha256"]) and HASH.fullmatch(s["build_info_sha256"])
            and s["scope"] == "operator_assisted_capture_not_acceptance",
            "invalid session identity")
    return s


def directories(root):
    entries = sorted(p for p in root.iterdir() if p.name != "session.json")
    require(len(entries) <= MAX_RECEIPTS, "too many records")
    for i, p in enumerate(entries, 1):
        require(p.name == f"{i:04d}" and p.is_dir() and not p.is_symlink(),
                "unexpected, missing or linked record directory")
    return entries


def png_chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(
        ">I", zlib.crc32(kind + data) & 0xffffffff)


def encode_png(width, height, bgra):
    require(0 < width and 0 < height and width * height <= MAX_PIXELS,
            "invalid client dimensions")
    require(len(bgra) == width * height * 4, "invalid pixel buffer")
    raw = bytearray()
    first = bytes((bgra[2], bgra[1], bgra[0]))
    uniform = True
    for y in range(height):
        row = bgra[y * width * 4:(y + 1) * width * 4]
        rgb = bytearray(width * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = row[2::4], row[1::4], row[0::4]
        if uniform and rgb != first * width:
            uniform = False
        raw.append(0)
        raw.extend(rgb)
    require(not uniform, "uniform/black capture: inspect display and retry")
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (SIGNATURE + png_chunk(b"IHDR", header)
            + png_chunk(b"IDAT", zlib.compress(raw, 6)) + png_chunk(b"IEND", b""))


def capture_windows(pid, exe):
    """Capture the visible foreground client area, never an entire desktop file."""
    require(os.name == "nt", "capture requires an interactive Windows desktop")
    from ctypes import wintypes as w
    u, g, k = ctypes.WinDLL("user32", use_last_error=True), ctypes.WinDLL(
        "gdi32", use_last_error=True), ctypes.WinDLL("kernel32", use_last_error=True)

    def bind(dll, name, result, *args):
        fn = getattr(dll, name)
        fn.restype, fn.argtypes = result, args
        return fn

    # Thread-local DPI context also works if the process manifest set its DPI mode.
    # This CLI exits after one capture; no GUI application's context is modified.
    dpi = bind(u, "SetThreadDpiAwarenessContext", ctypes.c_void_p, ctypes.c_void_p)
    require(dpi(ctypes.c_void_p(-4)), "per-monitor DPI awareness unavailable")
    foreground = bind(u, "GetForegroundWindow", w.HWND)
    owner = bind(u, "GetWindowThreadProcessId", w.DWORD, w.HWND, ctypes.POINTER(w.DWORD))
    visible = bind(u, "IsWindowVisible", w.BOOL, w.HWND)
    iconic = bind(u, "IsIconic", w.BOOL, w.HWND)
    rect_fn = bind(u, "GetClientRect", w.BOOL, w.HWND, ctypes.POINTER(w.RECT))
    screen = bind(u, "ClientToScreen", w.BOOL, w.HWND, ctypes.POINTER(w.POINT))
    metric = bind(u, "GetSystemMetrics", ctypes.c_int, ctypes.c_int)
    getdc = bind(u, "GetDC", w.HDC, w.HWND)
    releasedc = bind(u, "ReleaseDC", ctypes.c_int, w.HWND, w.HDC)
    openproc = bind(k, "OpenProcess", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
    close = bind(k, "CloseHandle", w.BOOL, w.HANDLE)
    image_name = bind(k, "QueryFullProcessImageNameW", w.BOOL, w.HANDLE, w.DWORD,
                      w.LPWSTR, ctypes.POINTER(w.DWORD))
    times = bind(k, "GetProcessTimes", w.BOOL, w.HANDLE, *([ctypes.POINTER(w.FILETIME)] * 4))
    wait = bind(k, "WaitForSingleObject", w.DWORD, w.HANDLE, w.DWORD)
    compatible = bind(g, "CreateCompatibleDC", w.HDC, w.HDC)
    deletedc = bind(g, "DeleteDC", w.BOOL, w.HDC)
    dib = bind(g, "CreateDIBSection", w.HANDLE, w.HDC, ctypes.c_void_p, w.UINT,
               ctypes.POINTER(ctypes.c_void_p), w.HANDLE, w.DWORD)
    select = bind(g, "SelectObject", w.HANDLE, w.HDC, w.HANDLE)
    delete = bind(g, "DeleteObject", w.BOOL, w.HANDLE)
    blit = bind(g, "BitBlt", w.BOOL, w.HDC, ctypes.c_int, ctypes.c_int,
                ctypes.c_int, ctypes.c_int, w.HDC, ctypes.c_int, ctypes.c_int, w.DWORD)
    flush = bind(g, "GdiFlush", w.BOOL)

    def target():
        hwnd = foreground()
        actual = w.DWORD()
        require(hwnd and owner(hwnd, ctypes.byref(actual)) and actual.value == pid,
                "foreground window is not the requested NODES PID")
        require(visible(hwnd) and not iconic(hwnd), "window not visible or minimized")
        rect, point = w.RECT(), w.POINT(0, 0)
        require(rect_fn(hwnd, ctypes.byref(rect)) and screen(hwnd, ctypes.byref(point)),
                "cannot read client coordinates")
        width, height = rect.right - rect.left, rect.bottom - rect.top
        x, y = point.x, point.y
        vx, vy, vw, vh = (metric(i) for i in (76, 77, 78, 79))
        require(0 < width and 0 < height and width * height <= MAX_PIXELS
                and vx <= x and vy <= y and x + width <= vx + vw and y + height <= vy + vh,
                "client is empty, too large, or partly outside virtual display")
        return hwnd, x, y, width, height

    # QUERY_LIMITED_INFORMATION | SYNCHRONIZE; never read process memory.
    proc = openproc(0x1000 | 0x100000, False, pid)
    require(proc, "cannot open requested process")
    try:
        buf, size = ctypes.create_unicode_buffer(32768), w.DWORD(32768)
        require(image_name(proc, 0, buf, ctypes.byref(size)), "cannot identify executable")
        require(os.path.samefile(buf.value, exe), "foreground process executable differs from package")
        timestamps = [w.FILETIME() for _ in range(4)]
        require(times(proc, *(ctypes.byref(t) for t in timestamps)), "cannot identify process lifetime")
        born = (timestamps[0].dwHighDateTime << 32) | timestamps[0].dwLowDateTime
        require(wait(proc, 0) == 0x102, "process not running")
        start = target()
        hwnd, x, y, width, height = start
        src = getdc(None)
        require(src, "cannot acquire display DC")
        mem = bitmap = old = None
        selected = False
        try:
            mem = compatible(src)
            require(mem, "cannot allocate compatible DC")
            # BITMAPINFOHEADER, 32-bit uncompressed top-down DIB.
            info = ctypes.create_string_buffer(struct.pack(
                "<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0))
            bits = ctypes.c_void_p()
            bitmap = dib(src, info, 0, ctypes.byref(bits), None, 0)
            require(bitmap and bits.value, "cannot allocate capture bitmap")
            old = select(mem, bitmap)
            selected = bool(old and old != ctypes.c_void_p(-1).value)
            require(selected, "cannot select capture bitmap")
            require(blit(mem, 0, 0, width, height, src, x, y, 0x00CC0020)
                    and flush(), "screen capture failed")
            pixels = ctypes.string_at(bits.value, width * height * 4)
            require(target() == start and wait(proc, 0) == 0x102,
                    "foreground, client rectangle or process changed during capture")
        finally:
            if selected:
                select(mem, old)
            if bitmap:
                delete(bitmap)
            if mem:
                deletedc(mem)
            releasedc(None, src)
        return encode_png(width, height, pixels), {
            "pid": pid, "process_creation_filetime": born, "client_px": [x, y, width, height],
            "method": "foreground_client_gdi_screen_copy",
        }
    finally:
        close(proc)


def record(root, s, stage, phase, action, detail, png=None, capture=None):
    require(stage in STAGES and phase in ("before", "after", "blocked")
            and text_ok(action) and text_ok(detail), "invalid stage, phase or operator text")
    require((phase == "blocked" and png is None and capture is None)
            or (phase != "blocked" and png is not None and capture is not None),
            "blocked records must not contain screenshots; before/after require one")
    # Refuse to append to an already corrupted/interrupted run, and never
    # leave a newly written after receipt without its earlier before receipt.
    previous = verify(root)
    require(phase != "after" or "before" not in
            previous["missing_capture_phases"].get(stage, []),
            "after requires an earlier before receipt")
    seq = previous["receipts"] + 1
    require(seq <= MAX_RECEIPTS, "receipt limit reached")
    folder = root / f"{seq:04d}"
    folder.mkdir()  # No overwrite or concurrent writer.
    r = {"schema": 1, "sequence": seq, "source_sha": s["source_sha"],
         "session_sha256": sha256(root / "session.json"), "stage": stage, "phase": phase,
         "action": action, "detail": detail, "utc": utc(), "capture": capture,
         "screenshot_sha256": None}
    if png is not None:
        with (folder / "screen.png").open("xb") as f:
            f.write(png)
        r["screenshot_sha256"] = sha256(folder / "screen.png")
    write_json(folder / "receipt.json", r)
    return r


def verify(root):
    s = session(root)
    session_hash = sha256(root / "session.json")
    seen = {stage: set() for stage in STAGES}
    blocked = []
    receipts = directories(root)
    for i, folder in enumerate(receipts, 1):
        r = read_json(folder / "receipt.json")
        require(r["schema"] == 1 and r["sequence"] == i and r["source_sha"] == s["source_sha"]
                and r["session_sha256"] == session_hash and r["stage"] in STAGES
                and r["phase"] in ("before", "after", "blocked")
                and text_ok(r["action"]) and text_ok(r["detail"]), "receipt identity mismatch")
        stage, phase = r["stage"], r["phase"]
        expected_files = {"receipt.json"}
        if phase == "blocked":
            require(r["capture"] is None and r["screenshot_sha256"] is None,
                    "blocked receipt contains screenshot metadata")
            blocked.append({"sequence": i, "stage": stage, "reason": r["detail"]})
        else:
            expected_files.add("screen.png")
            p, c = folder / "screen.png", r["capture"]
            require(p.is_file() and not p.is_symlink() and p.stat().st_size <= 128 * 1024**2
                    and sha256(p) == r["screenshot_sha256"], "screenshot missing or changed")
            require(c["method"] == "foreground_client_gdi_screen_copy"
                    and type(c["pid"]) is int and c["pid"] > 0
                    and type(c["process_creation_filetime"]) is int
                    and c["process_creation_filetime"] > 0, "invalid process identity")
            with p.open("rb") as f:
                header = f.read(24)
            require(len(header) == 24 and header[:8] == SIGNATURE
                    and header[8:16] == b"\x00\x00\x00\rIHDR", "invalid PNG header")
            width, height = struct.unpack(">II", header[16:24])
            rect = c["client_px"]
            require(len(rect) == 4 and all(type(n) is int for n in rect)
                    and rect[2:] == [width, height] and 0 < width * height <= MAX_PIXELS
                    and width > 0 and height > 0, "PNG and client dimensions differ")
            if phase == "after":
                require("before" in seen[stage], "after receipt has no earlier before")
            seen[stage].add(phase)
        require({p.name for p in folder.iterdir()} == expected_files, "unexpected receipt files")
    missing = {stage: sorted({"before", "after"} - phases)
               for stage, phases in seen.items() if phases != {"before", "after"}}
    return {"source_sha": s["source_sha"], "host": s["host"], "receipts": len(receipts),
            "missing_capture_phases": missing, "blocked": blocked,
            "integrity": "checked", "acceptance": "not_evaluated"}


class CaptureTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / "日本語 run"
        self.exe = Path(self.tmp.name) / "NODES3D.exe"
        self.info = Path(self.tmp.name) / "BUILD-INFO.txt"
        self.exe.write_bytes(b"synthetic executable")
        self.info.write_text("Commit: " + "a" * 40 + "\n", encoding="utf-8")
        init(self.root, "a" * 40, self.exe, self.info)
        self.s = session(self.root)
        self.png = encode_png(2, 1, bytes((0, 0, 255, 0, 0, 255, 0, 0)))
        self.capture = {"pid": 42, "process_creation_filetime": 123,
                        "client_px": [-2, 0, 2, 1],
                        "method": "foreground_client_gdi_screen_copy"}

    def shot(self, phase="before"):
        return record(self.root, self.s, "startup", phase, "test action", "synthetic",
                      self.png, self.capture)

    def test_png_rgb_and_crc(self):
        p = self.png
        self.assertEqual(p[:8], SIGNATURE)
        pos, data = 8, b""
        while pos < len(p):
            size = struct.unpack(">I", p[pos:pos + 4])[0]
            kind = p[pos + 4:pos + 8]
            payload = p[pos + 8:pos + 8 + size]
            crc = struct.unpack(">I", p[pos + 8 + size:pos + 12 + size])[0]
            self.assertEqual(crc, zlib.crc32(kind + payload) & 0xffffffff)
            if kind == b"IDAT":
                data += payload
            pos += 12 + size
        self.assertEqual(zlib.decompress(data), b"\x00\xff\x00\x00\x00\xff\x00")

    def test_uniform_and_wrong_length(self):
        for payload in (bytes(8), bytes(7)):
            with self.assertRaises(ValueError):
                encode_png(2, 1, payload)

    def test_blocked_and_incomplete_not_acceptance(self):
        self.shot()
        self.shot("after")
        record(self.root, self.s, "ai_same_session", "blocked", "connect", "not available")
        result = verify(self.root)
        self.assertNotIn("startup", result["missing_capture_phases"])
        self.assertEqual(result["blocked"][0]["stage"], "ai_same_session")
        self.assertEqual(result["acceptance"], "not_evaluated")

    def test_modified_image(self):
        self.shot()
        (self.root / "0001/screen.png").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            verify(self.root)

    def test_after_without_before(self):
        with self.assertRaises(ValueError):
            self.shot("after")
        self.assertFalse((self.root / "0001").exists())
        self.shot()
        self.shot("after")
        self.assertNotIn("startup", verify(self.root)["missing_capture_phases"])

    def test_verify_rejects_reordered_receipt(self):
        self.shot()
        self.shot("after")
        a, b = self.root / "0001", self.root / "0002"
        temporary = self.root / "swap"
        a.rename(temporary)
        b.rename(a)
        temporary.rename(b)
        with self.assertRaises(ValueError):
            verify(self.root)

    def test_append_to_corrupt_run_rejected(self):
        self.shot()
        (self.root / "0001/screen.png").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            record(self.root, self.s, "box_create", "blocked", "box", "not available")
        self.assertFalse((self.root / "0002").exists())

    def test_append_to_interrupted_run_rejected(self):
        (self.root / "0001").mkdir()
        with self.assertRaises(ValueError):
            self.shot()
        self.assertFalse((self.root / "0002").exists())

    def test_incomplete_receipt(self):
        (self.root / "0001").mkdir()
        with self.assertRaises(ValueError):
            verify(self.root)

    def test_wrong_build_sha(self):
        with self.assertRaises(ValueError):
            init(self.root.parent / "wrong", "b" * 40, self.exe, self.info)

    def test_changed_session(self):
        self.shot()
        with (self.root / "session.json").open("a", encoding="utf-8") as f:
            f.write("\n")
        with self.assertRaises(ValueError):
            verify(self.root)

    def test_png_dimensions(self):
        self.capture["client_px"][2] = 99
        self.shot()
        with self.assertRaises(ValueError):
            verify(self.root)

    def test_blocked_with_image_refused(self):
        with self.assertRaises(ValueError):
            self.shot("blocked")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)
    i = sub.add_parser("init")
    i.add_argument("root", type=Path)
    i.add_argument("--source-sha", required=True)
    i.add_argument("--exe", type=Path, required=True)
    i.add_argument("--build-info", type=Path, required=True)
    for command in ("shot", "blocked"):
        a = sub.add_parser(command)
        a.add_argument("root", type=Path)
        a.add_argument("stage", choices=STAGES)
        a.add_argument("--action", required=True)
        a.add_argument("--detail", required=True, help="observed result or reason; no secrets")
        if command == "shot":
            a.add_argument("--phase", required=True, choices=("before", "after"))
            a.add_argument("--exe", type=Path, required=True)
            a.add_argument("--pid", type=int, required=True)
            a.add_argument("--delay", type=int, default=5)
    v = sub.add_parser("verify")
    v.add_argument("root", type=Path)
    sub.add_parser("self-test")
    a = p.parse_args()
    try:
        if a.cmd == "self-test":
            return 0 if unittest.TextTestRunner(verbosity=2).run(
                unittest.defaultTestLoader.loadTestsFromTestCase(CaptureTests)).wasSuccessful() else 1
        if a.cmd == "init":
            init(a.root, a.source_sha, a.exe, a.build_info)
            return 0
        if a.cmd == "verify":
            print(json.dumps(verify(a.root), ensure_ascii=True, indent=2))
            return 0
        s = session(a.root)
        if a.cmd == "blocked":
            record(a.root, s, a.stage, "blocked", a.action, a.detail)
            return 0
        require(os.name == "nt" and s["host"] == "Windows", "Windows capture session required")
        require(0 < a.pid <= 0xffffffff and 0 <= a.delay <= 30, "invalid PID or delay")
        require(sha256(a.exe) == s["exe_sha256"], "executable hash differs from session")
        require(text_ok(a.action) and text_ok(a.detail), "invalid operator text")
        print(f"Switch to NODES PID {a.pid} within {a.delay} seconds.", flush=True)
        time.sleep(a.delay)
        png, meta = capture_windows(a.pid, a.exe)
        require(sha256(a.exe) == s["exe_sha256"], "executable changed during capture")
        record(a.root, s, a.stage, a.phase, a.action, a.detail, png, meta)
        return 0
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        print(f"capture/evidence error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
