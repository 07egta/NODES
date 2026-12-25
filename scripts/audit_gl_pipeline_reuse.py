#!/usr/bin/env python3
"""Developer-only audit of native Glow/OpenGL pipeline creation calls.

Capture a single-window session (same GPU, driver, build mode and scenario):
  apitrace trace --api gl --output nodes.trace NODES3D.exe
  apitrace dump --verbose --color=never nodes.trace > nodes.txt
Use an unfiltered UTF-8 dump (PowerShell 7 or cmd redirection). Identify the
swap call just before and just after the measured scenario. Run:
  python scripts/audit_gl_pipeline_reuse.py nodes.txt --start-swap 100 \
      --end-swap 900 --sha FULL_BUILD_SHA --scenario mode-switch
Repeat for each build. Optional --frame-ms CSV has header end_call,frame_ms;
provide one externally measured interval per ending swap in the same window.
Record measurement method, GPU/driver, resolution, vsync and warmup separately.
Do not compare traced vs untraced timings or treat replay as native latency.
Never upload raw captures of private projects; output contains no GL arguments.
Counts are API calls, not successful object creations, unique configurations,
driver-internal compilations or GPU time. An absent timing sample is null.
"""

import argparse
import csv
import io
import json
import math
import re
import statistics
import unittest


CALL = re.compile(r"^(\d+)\s+(?:@[0-9a-fA-F]+\s+)?([A-Za-z_]\w*)\(")
SWAP = {"SwapBuffers", "wglSwapBuffers", "glXSwapBuffers", "eglSwapBuffers",
        "eglSwapBuffersWithDamageKHR", "eglSwapBuffersWithDamageEXT"}
GROUPS = {
    "shader_create_calls": {"glCreateShader", "glCreateShaderObjectARB"},
    "shader_compile_calls": {"glCompileShader", "glCompileShaderARB"},
    "program_create_calls": {"glCreateProgram", "glCreateProgramObjectARB"},
    "program_link_calls": {"glLinkProgram", "glLinkProgramARB"},
    "combined_shader_program_calls": {"glCreateShaderProgramv", "glCreateShaderProgramvEXT",
                                      "glCreateShaderProgramEXT"},
    "program_pipeline_object_calls": {"glGenProgramPipelines", "glCreateProgramPipelines",
                                      "glGenProgramPipelinesEXT"},
    "program_binary_calls": {"glProgramBinary", "glProgramBinaryOES"},
    "context_create_calls": {"wglCreateContext", "wglCreateLayerContext", "wglCreateContextAttribsARB",
                             "glXCreateContext", "glXCreateNewContext", "glXCreateContextAttribsARB",
                             "eglCreateContext"},
}
EVENT = {name: group for group, names in GROUPS.items() for name in names}


def audit(lines, start, end):
    if not 0 <= start < end:
        raise ValueError("invalid swap range")
    counts = dict.fromkeys(GROUPS, 0)
    frames = []
    last = None
    for line in lines:
        match = CALL.match(line)
        if not match:
            continue  # shader source, multiline argument, or whitespace
        number, name = int(match[1]), match[2]
        if number < start and last is None:
            continue
        if last is None:
            if number != start or name not in SWAP:
                raise ValueError("start boundary is not a recorded swap")
            last = number
            continue
        if number != last + 1 or "// incomplete" in line:
            raise ValueError("missing, incomplete or out-of-order call in window")
        last = number
        if name in EVENT:
            counts[EVENT[name]] += 1
        if name in SWAP:
            frames.append({"end_call": number, **counts})
            counts = dict.fromkeys(GROUPS, 0)
            if len(frames) > 10000:
                raise ValueError("select at most 10000 frames")
        if number == end:
            if name not in SWAP:
                raise ValueError("end boundary is not a recorded swap")
            return frames
        if number > end:
            break
    raise ValueError("missing end boundary")


def timing_summary(stream, frames):
    reader = csv.DictReader(stream)
    if reader.fieldnames != ["end_call", "frame_ms"]:
        raise ValueError("expected CSV header end_call,frame_ms")
    times = []
    for row in reader:
        if len(times) >= len(frames) or int(row["end_call"]) != frames[len(times)]["end_call"]:
            raise ValueError("timing rows must match swap call IDs in order")
        value = float(row["frame_ms"])
        if not math.isfinite(value) or value < 0:
            raise ValueError("invalid frame interval")
        times.append(value)
    if len(times) != len(frames):
        raise ValueError("missing frame timing rows")
    ordered = sorted(times)
    return {"samples_ms": times, "median_ms": statistics.median(times),
            "p95_ms": ordered[math.ceil(len(times) * .95) - 1], "max_ms": max(times)}


class Fixtures(unittest.TestCase):
    def test_repeated_vs_reused(self):
        # Synthetic call sequences only: not NODES measurements.
        before = audit(io.StringIO("0 SwapBuffers()\n1 glCreateProgram()\n"
                                   "2 glLinkProgram()\n3 SwapBuffers()\n"
                                   "4 glCreateProgram()\n5 glLinkProgram()\n6 SwapBuffers()\n"), 0, 6)
        after = audit(io.StringIO("0 SwapBuffers()\n1 glUseProgram()\n2 SwapBuffers()\n"
                                  "3 glUseProgram()\n4 SwapBuffers()\n"), 0, 4)
        self.assertEqual(sum(f["program_create_calls"] for f in before), 2)
        self.assertEqual(sum(f["program_link_calls"] for f in before), 2)
        self.assertEqual(sum(f["program_create_calls"] for f in after), 0)
        self.assertEqual(timing_summary(io.StringIO("end_call,frame_ms\n3,4\n6,8\n"),
                                        before)["median_ms"], 6)

    def test_invalid_evidence(self):
        for dump in ("0 SwapBuffers()\n2 SwapBuffers()\n",
                     "0 SwapBuffers()\n1 glUseProgram()\n",
                     "0 SwapBuffers()\n1 SwapBuffers() // incomplete\n"):
            with self.assertRaises(ValueError):
                audit(io.StringIO(dump), 0, 1)
        frames = audit(io.StringIO("0 @a eglSwapBuffers()\n1 @a eglSwapBuffers()\n"), 0, 1)
        for rows in ("2,4\n", "1,nan\n", "1,-2\n", "", "1,4\n1,4\n"):
            with self.assertRaises(ValueError):
                timing_summary(io.StringIO("end_call,frame_ms\n" + rows), frames)

    def test_context_and_combined_calls(self):
        frames = audit(io.StringIO("9 wglSwapBuffers()\n10 wglCreateContext()\n"
                                   "11 glCreateShaderProgramv()\n12 glGenProgramPipelines()\n"
                                   "13 wglSwapBuffers()\n"), 9, 13)
        self.assertEqual(frames[0]["context_create_calls"], 1)
        self.assertEqual(frames[0]["combined_shader_program_calls"], 1)
        self.assertEqual(frames[0]["program_pipeline_object_calls"], 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("dump", nargs="?")
    parser.add_argument("--start-swap", type=int)
    parser.add_argument("--end-swap", type=int)
    parser.add_argument("--sha")
    parser.add_argument("--scenario")
    parser.add_argument("--frame-ms")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return 0 if unittest.TextTestRunner().run(unittest.defaultTestLoader.loadTestsFromTestCase(Fixtures)).wasSuccessful() else 1
    if not args.dump or args.start_swap is None or args.end_swap is None or not args.scenario or not re.fullmatch(r"[0-9a-f]{40}", args.sha or ""):
        parser.error("dump, start/end swap, scenario and full build SHA are required")
    try:
        with open(args.dump, encoding="utf-8-sig") as stream:
            frames = audit(stream, args.start_swap, args.end_swap)
        timing = None
        if args.frame_ms:
            with open(args.frame_ms, encoding="utf-8-sig", newline="") as stream:
                timing = timing_summary(stream, frames)
        print(json.dumps({"declared_build_sha": args.sha, "scenario": args.scenario,
                          "start_swap": args.start_swap, "end_swap": args.end_swap,
                          "frames": len(frames), "totals": {g: sum(f[g] for f in frames) for g in GROUPS},
                          "per_frame": frames, "external_frame_timing": timing}, indent=2, allow_nan=False))
    except (OSError, ValueError, TypeError, KeyError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
