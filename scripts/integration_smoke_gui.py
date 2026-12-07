#!/usr/bin/env python3
"""Capture a real NODES GUI after opening an already validated .morph.

Run in an isolated graphical session (for CI, xvfb-run). This is evidence
of the screenshot path, not pixel-level certification of the 3D geometry.
The existing Rust viewport raster test supplies independent pixel assertions.
"""
import argparse
import os
from pathlib import Path
import struct
import subprocess
import time


def capture(executable: Path, project: Path, output: Path, software: bool) -> None:
    executable = executable.resolve(strict=True)
    project = project.resolve(strict=True)
    output = output.resolve()
    output.mkdir(parents=False, exist_ok=False)
    profile = output / "profile"
    profile.mkdir()
    screenshot = output / "reloaded.png"
    log = output / "gui.log"
    env = dict(os.environ, XDG_DATA_HOME=str(profile),
               XDG_CONFIG_HOME=str(profile), XDG_CACHE_HOME=str(profile),
               LOCALAPPDATA=str(profile))
    command = [str(executable), "--compact-window", str(project),
               "--screenshot", str(screenshot)]
    if software:
        command.append("--software-rendering")
    with log.open("xb") as stream:
        process = subprocess.Popen(
            command,
            cwd=output, env=env, stdin=subprocess.DEVNULL,
            stdout=stream, stderr=subprocess.STDOUT,
        )
        try:
            deadline = time.monotonic() + 35
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError(f"GUI exited before capture: {process.returncode}")
                # The app logs success only after the PNG encoder returns.
                if screenshot.is_file() and b"Screenshot saved:" in log.read_bytes():
                    data = screenshot.read_bytes()
                    if (len(data) < 45 or data[:8] != b"\x89PNG\r\n\x1a\n"
                            or data[12:16] != b"IHDR"
                            or data[-12:] != b"\x00\x00\x00\x00IEND\xaeB\x60\x82"):
                        raise RuntimeError("GUI screenshot is incomplete or not PNG")
                    width, height = struct.unpack_from(">II", data, 16)
                    if width < 100 or height < 100:
                        raise RuntimeError(f"GUI screenshot too small: {width}x{height}")
                    print(f"GUI screenshot: {width}x{height}; {screenshot}", flush=True)
                    return
                time.sleep(0.1)
            raise RuntimeError("GUI screenshot did not complete within 35 seconds")
        finally:
            # Only the child spawned by this test is stopped. Screenshot mode
            # intentionally remains open; this is not a clean-shutdown test.
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--project", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--startup-summary", type=Path, required=True)
    args = parser.parse_args()
    modes = [line for line in args.startup_summary.read_text(encoding="utf-8").splitlines()
             if line.startswith("recommended mode: ")]
    if modes not in (["recommended mode: preferred"], ["recommended mode: software"]):
        raise RuntimeError("Startup probe has no unique successful graphics mode")
    software = modes == ["recommended mode: software"]
    capture(args.app, args.project, args.output_dir, software)


if __name__ == "__main__":
    main()
