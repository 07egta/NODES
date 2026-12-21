#!/usr/bin/env python3
"""Capture real NODES viewport images under an existing desktop/Xvfb session.

The images are evidence for human review, not a claim of pixel-perfect layout.
Requires Pillow. The existing --screenshot mode waits for evaluation and
captures the rendered application, including the model and node canvas.
"""

import argparse
import os
from pathlib import Path
import subprocess
import time

from PIL import Image


def valid_screenshot(path):
    """Reject incomplete, tiny or entirely uniform captures."""
    try:
        with Image.open(path) as image:
            if image.format != "PNG" or image.width < 800 or image.height < 540:
                return False
            extrema = image.convert("RGB").getextrema()
            return any(lo != hi for lo, hi in extrema)
    except (OSError, ValueError):
        return False


def capture(executable, project, folder, name, compact, timeout):
    screenshot = folder / f"{name}.png"
    log_path = folder / f"{name}.log"
    command = [str(executable), str(project), "--screenshot", str(screenshot)]
    if compact:
        command.append("--compact-window")
    env = dict(os.environ)
    # Software GL on Linux CI is a reproducible fallback, not a GPU benchmark.
    if os.name == "posix":
        env.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
    with log_path.open("wb") as log:
        process = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, env=env)
        try:
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                if valid_screenshot(screenshot):
                    print(f"Captured {name}: {screenshot}", flush=True)
                    return
                if process.poll() is not None:
                    raise RuntimeError(f"NODES exited before capture: {log_path}")
                time.sleep(0.25)
            raise TimeoutError(f"No valid screenshot after {timeout}s: {log_path}")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path, help="new output directory")
    parser.add_argument("--timeout", type=int, default=90)
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    executable = args.executable.resolve(strict=True)
    project = args.project.resolve(strict=True)
    folder = args.output.resolve()
    folder.mkdir(parents=True, exist_ok=False)
    capture(executable, project, folder, "standard", False, args.timeout)
    capture(executable, project, folder, "compact", True, args.timeout)


if __name__ == "__main__":
    main()
