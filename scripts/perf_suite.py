#!/usr/bin/env python3
"""Developer-only paired release performance runner (Python standard library)."""
import argparse
import contextlib
import csv
import hashlib
import json
import math
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = "examples/perf_suite.rs"
CASES = (
    "engine_cold", "engine_warm", "tree_lookup", "tree_flatten",
    "nurbs_curve", "nurbs_surface", "intersection", "boolean",
    "mesh_area", "mesh_topology", "project_save", "project_load",
    "stl_write", "stl_read",
)
SCALES = ("small", "medium", "large")
REGRESSION_RATIO = 1.15
TAIL_RATIO = 1.30
MEMORY_RATIO = 1.20
MIN_ABSOLUTE_MS = 0.05
MIN_MEMORY_BYTES = 8 * 1024 * 1024
SCHEMA = 1


def command(args, cwd=None, timeout=1800, env=None):
    return subprocess.run(
        [str(a) for a in args], cwd=cwd, env=env, timeout=timeout,
        check=True, text=True, encoding="utf-8", errors="replace",
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    ).stdout.strip()


def try_command(args):
    try:
        return command(args, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return None


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def utc():
    return datetime.now(timezone.utc).isoformat()


def percentiles(values):
    if not values or not all(math.isfinite(x) and x > 0 for x in values):
        raise ValueError("missing or invalid measurements")
    ordered = sorted(values)
    return {
        "n": len(values),
        **{f"p{p}": ordered[math.ceil(len(ordered) * p / 100) - 1]
           for p in (50, 95, 99)},
        "min": ordered[0], "max": ordered[-1],
        "p99_is_max": len(values) < 100,
    }


def environment(power_note, gpu_note):
    cpu, ram, gpu, power = None, None, None, None
    if platform.system() == "Windows":
        query = (
            "$ErrorActionPreference='Stop'; "
            "[pscustomobject]@{cpu=@(Get-CimInstance Win32_Processor | "
            "Select-Object Name,NumberOfCores,NumberOfLogicalProcessors); "
            "ram=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; "
            "gpu=@(Get-CimInstance Win32_VideoController | "
            "Select-Object Name,DriverVersion)} | ConvertTo-Json -Compress -Depth 4"
        )
        info = try_command(["powershell.exe", "-NoProfile", "-Command", query])
        if info:
            try:
                parsed = json.loads(info)
                cpu, ram, gpu = parsed["cpu"], parsed["ram"], parsed["gpu"]
            except (ValueError, KeyError):
                pass
        power = try_command(["powercfg", "/getactivescheme"])
    elif platform.system() == "Linux":
        if Path("/proc/cpuinfo").exists():
            cpu = next((line.split(":", 1)[1].strip()
                        for line in Path("/proc/cpuinfo").read_text().splitlines()
                        if line.startswith("model name")), None)
        if Path("/proc/meminfo").exists():
            ram = int(Path("/proc/meminfo").read_text().splitlines()[0].split()[1]) * 1024
        gpu = try_command(["lspci", "-nn"])
        power = try_command(["cat", "/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"])
    return {
        "os": platform.platform(), "architecture": platform.machine(),
        "cpu": cpu or platform.processor() or None, "logical_cpus": os.cpu_count(),
        "physical_ram_bytes": ram, "gpu_detected": gpu, "gpu_note": gpu_note,
        "power_scheme": power, "power_note": power_note,
        "rustc": try_command(["rustc", "--version", "--verbose"]),
        "cargo": try_command(["cargo", "--version"]),
        "python": platform.python_version(),
        "runner": os.getenv("RUNNER_NAME"), "image": os.getenv("ImageVersion"),
        "rust_flags": {k: v for k, v in sorted(os.environ.items())
                       if k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET")
                       or k.startswith("CARGO_PROFILE_")},
    }


@contextlib.contextmanager
def worktree(repo, revision, directory):
    command(["git", "-C", repo, "worktree", "add", "--detach", directory, revision])
    try:
        yield directory
    finally:
        command(["git", "-C", repo, "worktree", "remove", "--force", directory])


def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def build(checkout, target, source, gui):
    path = checkout / EXAMPLE
    path.write_bytes(source)
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_INCREMENTAL="0")
    args = ["cargo", "build", "--release", "--locked", "--example", "perf_suite"]
    if gui:
        args += ["--bin", gui_binary(checkout)]
    # Stream build output to CI. No build time enters operation samples.
    subprocess.run(args, cwd=checkout, env=env, check=True, timeout=2700)
    suffix = ".exe" if os.name == "nt" else ""
    return (target / "release" / "examples" / ("perf_suite" + suffix),
            target / "release" / (gui_binary(checkout) + suffix))


def invoke(exe, case, scale, samples, warmups, timeout):
    with tempfile.TemporaryDirectory(prefix="nodes-case-") as temp:
        fixture = Path(temp) / "fixture"
        fixture.mkdir()
        args = [str(exe), case, str(scale), str(samples), str(warmups), str(fixture)]
        # The native example reads its own OS high-water mark before exiting.
        # No wrapper process or sampling interval can hide the child's peak.
        with subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              text=True, encoding="utf-8", errors="replace") as p:
            try:
                stdout, stderr = p.communicate(timeout=timeout)
            except subprocess.TimeoutExpired:
                p.kill()
                p.communicate()
                raise
            if p.returncode:
                raise RuntimeError(f"case failed ({p.returncode}): {stderr[-4000:]}")
        row = json.loads(stdout)
        if (row["schema"], row["case"], row["scale"], row["warmups"],
                row["status"], row["debug_assertions"]) != (
                SCHEMA, case, scale, warmups, "MEASURED", False):
            raise ValueError("unexpected benchmark identity/profile")
        if len(row["samples_ms"]) != samples:
            raise ValueError("sample count mismatch")
        percentiles(row["samples_ms"])
        peak, method = row["peak_rss_bytes"], row["memory_method"]
        if peak is None:
            if method is not None:
                raise ValueError("memory method without measurement")
        elif (type(peak) is not int or peak <= 0 or not isinstance(method, str)
              or not method):
            raise ValueError("invalid peak memory measurement")
        # For read benchmarks demand byte-identical inputs across revisions.
        # A serializer change with the same byte count must not silently compare.
        if case in ("project_load", "stl_read"):
            name = "fixture.morph" if case == "project_load" else "fixture.stl"
            row["fixture"]["input_sha256"] = sha256(fixture / name)
        return row


def aggregate(runs):
    if not runs:
        raise ValueError("missing runs")
    first = runs[0]
    if any(row["fixture"] != first["fixture"] or row["warmups"] != first["warmups"]
           or row["case"] != first["case"] or row["scale"] != first["scale"] for row in runs):
        raise ValueError("fixture or method changed within a run")
    peaks = [row["peak_rss_bytes"] for row in runs]
    methods = {row["memory_method"] for row in runs}
    return {
        "fixture": first["fixture"], "warmups_per_process": first["warmups"],
        "processes": len(runs),
        "ms": percentiles([x for row in runs for x in row["samples_ms"]]),
        "process_medians_ms": [statistics.median(row["samples_ms"]) for row in runs],
        "peak_rss_bytes": percentiles(peaks) if None not in peaks and len(methods) == 1 else None,
        "memory_method": next(iter(methods)) if len(methods) == 1 else None,
        "raw_runs": runs,
    }


def compare(base, candidate):
    if base["fixture"] != candidate["fixture"]:
        raise ValueError("cannot compare different fixtures")
    if (base["processes"], base["warmups_per_process"], base["ms"]["n"]) != (
            candidate["processes"], candidate["warmups_per_process"], candidate["ms"]["n"]):
        raise ValueError("cannot compare different sample protocols")
    paired = [c / b for b, c in zip(base["process_medians_ms"],
                                   candidate["process_medians_ms"])]
    bm, cm = base["ms"], candidate["ms"]
    ratio = cm["p50"] / bm["p50"]
    tail_ratio = cm["p95"] / bm["p95"]
    # Require repeated evidence in process medians. On shared CI this is a
    # screening threshold, not a confidence interval or hardware certification.
    majority = sum(x > REGRESSION_RATIO for x in paired) > len(paired) / 2
    median_regression = (len(paired) >= 2 and majority and ratio > REGRESSION_RATIO
                         and cm["p50"] - bm["p50"] > MIN_ABSOLUTE_MS)
    tail_warning = tail_ratio > TAIL_RATIO and cm["p95"] - bm["p95"] > MIN_ABSOLUTE_MS
    memory_ratio = None
    memory_regression = False
    if (base["peak_rss_bytes"] and candidate["peak_rss_bytes"]
            and base["memory_method"] == candidate["memory_method"]):
        b, c = base["peak_rss_bytes"]["p50"], candidate["peak_rss_bytes"]["p50"]
        memory_ratio = c / b
        memory_regression = (len(paired) >= 2 and memory_ratio > MEMORY_RATIO
                             and c - b > MIN_MEMORY_BYTES)
    return {
        "p50_ratio_candidate_over_base": ratio, "p95_ratio_candidate_over_base": tail_ratio,
        "paired_process_median_ratios": paired, "speedup_p50": 1 / ratio,
        "ten_x_vs_selected_base": ratio <= 0.1,
        "peak_memory_ratio": memory_ratio, "memory_regression": memory_regression,
        "median_regression": median_regression, "tail_warning": tail_warning,
        "status": ("REGRESSION" if median_regression or memory_regression
                   else "WARN" if tail_warning or memory_ratio is None else "NO_REGRESSION_DETECTED"),
    }


def isolated_gui_env(directory):
    env = dict(os.environ)
    for key in ("LOCALAPPDATA", "APPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"):
        p = directory / key
        p.mkdir()
        env[key] = str(p)
    return env


def startup_once(exe, software):
    with tempfile.TemporaryDirectory(prefix="nodes-start-") as tmp:
        directory = Path(tmp)
        report = directory / "probe.txt"
        env = isolated_gui_env(directory)
        args = [str(exe), "--startup-probe", str(report)]
        if software:
            args += ["--software-rendering"]
        start = time.perf_counter()
        marker_ms = None
        with subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as process:
            try:
                while time.perf_counter() - start < 30:
                    if report.exists() and "frame-rendered" in report.read_text(
                            encoding="utf-8", errors="replace").splitlines():
                        marker_ms = (time.perf_counter() - start) * 1000
                        break
                    if process.poll() is not None:
                        break
                    time.sleep(0.005)
                if marker_ms is None or process.wait(timeout=10) != 0:
                    raise RuntimeError("startup probe failed or no rendered frame")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
    return marker_ms


def startup_summary(values, software):
    return {
        "status": "MEASURED", "scope": "external launch to screenshot-verified probe marker",
        "cache": "new process/profile; OS file cache not flushed",
        "rendering": "software requested" if software else "hardware preferred, not proof of adapter",
        "raw_ms": values, "ms": percentiles(values),
        "target_p95_1000ms": percentiles(values)["p95"] <= 1000,
    }


def write_json(path, report):
    path.write_text(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
                    encoding="utf-8")


def markdown(report):
    lines = [
        "# NODES performance comparison", "",
        f"Baseline: {report.get('baseline_sha') or 'none'}  ",
        f"Candidate: {report['candidate_sha']}  ",
        f"Fixture SHA-256: {report['fixture_sha256']}  ",
        f"Status: **{report['status']}**", "",
        "| Case / scale | Base p50 / p95 / p99 (ms) | Candidate p50 / p95 / p99 (ms) | Peak RSS p50 (MiB) | Speedup vs base | 10x target | Gate |",
        "|---|---:|---:|---:|---:|---|---|",
    ]
    for row in report["cases"]:
        label = f"{row['case']} / {SCALES[row['scale']]}"
        if row["status"] == "FAILED":
            lines.append(f"| {label} | — | — | — | — | — | FAILED |")
            continue
        c = row["candidate"]
        m = c["ms"]
        peak = c["peak_rss_bytes"]
        memory = f"{peak['p50'] / 1048576:.2f}" if peak else "UNMEASURED"
        comp = row.get("comparison")
        gain = f"{comp['speedup_p50']:.3f}x" if comp else "—"
        gate = comp["status"] if comp else "NO BASELINE"
        base_ms = row.get("base", {}).get("ms")
        base_text = (" / ".join(f"{base_ms[k]:.3f}" for k in ("p50", "p95", "p99"))
                     if base_ms else "—")
        target = ("YES" if comp["ten_x_vs_selected_base"] else "NO") if comp else "—"
        lines.append(f"| {label} | {base_text} | {m['p50']:.3f} / {m['p95']:.3f} / "
                     f"{m['p99']:.3f} | {memory} | {gain} | {target} | {gate} |")
    lines += ["", "## Product targets", "",
              "- Startup <= 1 second: see startup probe evidence, if requested.",
              "- 60 FPS: UNMEASURED by this headless run; use Windows display trace import.",
              "- 10x major kernels: per-case speedup versus the explicitly selected base only; "
              "a PR-base comparison is not a long-term target baseline.",
              "- Rhino/Grasshopper: UNVERIFIED.",
              "- p99 with fewer than 100 samples is the maximum, not a stable tail estimate.",
              "- Peak RSS includes fixtures, validation and allocator high-water mark; not GPU VRAM.",
              "- CI is a noisy screening environment; repeat suspect results on the target laptop."]
    if report.get("startup"):
        for key, value in report["startup"].items():
            if value.get("status") == "MEASURED":
                lines.append(f"- {key} startup p95: {value['ms']['p95']:.3f} ms; "
                             f"target met: {value['target_p95_1000ms']}.")
            else:
                lines.append(f"- {key} startup: FAILED; see JSON.")
    return "\n".join(lines) + "\n"


def run(args):
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    repo = args.repo.resolve()
    candidate_sha = command(["git", "-C", repo, "rev-parse", "--verify", "--end-of-options", args.candidate + "^{commit}"])
    base_sha = (command(["git", "-C", repo, "rev-parse", "--end-of-options", args.base + "^{commit}"])
                if args.base else None)
    source = (ROOT / EXAMPLE).read_bytes()
    report = {
        "schema": SCHEMA, "timestamp_utc": utc(), "candidate_sha": candidate_sha,
        "baseline_sha": base_sha, "fixture_sha256": hashlib.sha256(source).hexdigest(),
        "runner_sha256": sha256(__file__), "environment": environment(args.power, args.gpu),
        "configuration": {"profile": "release --locked", "samples": args.samples,
                          "warmups": args.warmups, "blocks": args.blocks,
                          "order": "AB/BA alternating, one process per case",
                          "scales": args.scales, "cases": args.cases,
                          "timeout_per_process_s": args.timeout},
        "thresholds": {"median_ratio": REGRESSION_RATIO, "p95_warning_ratio": TAIL_RATIO,
                       "peak_memory_ratio": MEMORY_RATIO, "min_ms": MIN_ABSOLUTE_MS,
                       "min_memory_bytes": MIN_MEMORY_BYTES},
        "cases": [], "status": "INCOMPLETE", "startup": {},
    }

    def checkpoint():
        write_json(output / "report.json", report)
        (output / "report.md").write_text(markdown(report), encoding="utf-8")

    checkpoint()
    try:
        with tempfile.TemporaryDirectory(prefix="nodes-perf-build-") as temp, \
                contextlib.ExitStack() as stack:
            tmp = Path(temp)
            refs = {"candidate": candidate_sha}
            if base_sha:
                refs = {"base": base_sha, **refs}
            executables = {}
            for key, rev in refs.items():
                checkout = stack.enter_context(worktree(repo, rev, tmp / key))
                exe, gui = build(checkout, tmp / (key + "-target"), source, args.startup > 0)
                executables[key] = (exe, gui)
                report.setdefault("builds", {})[key] = {
                    "commit": rev, "exe_sha256": sha256(exe),
                    "cargo_lock_sha256": sha256(checkout / "Cargo.lock"),
                }
                checkpoint()
            for scale in args.scales:
                for case in args.cases:
                    raw = {key: [] for key in refs}
                    row = {"case": case, "scale": scale, "status": "FAILED"}
                    try:
                        for block in range(args.blocks):
                            order = list(refs) if block % 2 == 0 else list(reversed(refs))
                            for key in order:
                                print(f"{case}/{SCALES[scale]} {key} block {block + 1}",
                                      flush=True)
                                raw[key].append(invoke(executables[key][0], case, scale,
                                                       args.samples, args.warmups, args.timeout))
                        row["candidate"] = aggregate(raw["candidate"])
                        if base_sha:
                            row["base"] = aggregate(raw["base"])
                            row["comparison"] = compare(row["base"], row["candidate"])
                        row["status"] = "MEASURED"
                    except (OSError, subprocess.SubprocessError, ValueError, RuntimeError,
                            KeyError, TypeError) as exc:
                        row.update(error=str(exc), partial_runs=raw)
                    report["cases"].append(row)
                    checkpoint()
            if args.startup:
                raw_startup = {key: [] for key in refs}
                for index in range(args.startup):
                    order = list(refs) if index % 2 == 0 else list(reversed(refs))
                    for key in order:
                        if key in report["startup"]:
                            continue
                        try:
                            raw_startup[key].append(startup_once(executables[key][1],
                                                                 args.software))
                        except (OSError, subprocess.SubprocessError, ValueError, RuntimeError) as exc:
                            report["startup"][key] = {"status": "FAILED", "error": str(exc),
                                                       "partial_ms": raw_startup[key]}
                    checkpoint()
                for key in refs:
                    if key not in report["startup"]:
                        report["startup"][key] = startup_summary(raw_startup[key], args.software)
                checkpoint()
        failed = any(row["status"] != "MEASURED" for row in report["cases"])
        failed |= any(row["status"] != "MEASURED" for row in report["startup"].values())
        regressed = any(row.get("comparison", {}).get("status") == "REGRESSION"
                        for row in report["cases"])
        report["status"] = "FAILED" if failed else "REGRESSION" if regressed else "MEASURED"
        checkpoint()
        return 1 if failed or (regressed and args.gate) else 0
    except (OSError, subprocess.SubprocessError, ValueError, RuntimeError) as exc:
        report.update(status="FAILED", error=str(exc))
        checkpoint()
        raise


def ui_report(args):
    # Do not pool already summarized profile percentiles across sessions.
    sessions = []
    for path in args.profiles:
        profile = json.loads(path.read_text(encoding="utf-8"))
        if profile["schema"] != 1:
            raise ValueError("unsupported UI profile schema")
        sessions.append({"sha256": sha256(path), "profile": profile})
    frames = None
    if args.presentmon:
        with args.presentmon.open(newline="", encoding="utf-8-sig") as stream:
            reader = csv.DictReader(stream)
            required = {"Application", "SwapChainAddress", "MsBetweenDisplayChange"}
            if not required.issubset(reader.fieldnames or []):
                raise ValueError("need legacy PresentMon display-change CSV columns")
            rows = [r for r in reader if r["Application"].casefold() == args.application.casefold()]
        chains = {r["SwapChainAddress"] for r in rows}
        selected = args.swapchain or (next(iter(chains)) if len(chains) == 1 else None)
        if selected not in chains:
            raise ValueError("select exactly one measured swapchain")
        rows = [r for r in rows if r["SwapChainAddress"] == selected]
        values = []
        missing = 0
        for row in rows:
            try:
                value = float(row["MsBetweenDisplayChange"])
                if not math.isfinite(value) or value <= 0:
                    raise ValueError()
                values.append(value)
            except (TypeError, ValueError):
                missing += 1
        summary = percentiles(values)
        fps = 1000 * len(values) / sum(values)
        frames = {
            "sha256": sha256(args.presentmon), "application": args.application,
            "swapchain": selected, "raw_ms": values, "ms": summary,
            "display_interval_equivalent_fps": fps, "missing_or_zero_rows": missing,
            "target_60fps": summary["p95"] <= 1000 / 60 and fps >= 60
                             if len(values) >= 100 and not missing else None,
            "scope": "valid display-change intervals in user-captured active segment",
        }
    result = {"schema": SCHEMA, "timestamp_utc": utc(), "source_revision": args.revision,
              "fixture": args.fixture, "protocol": args.protocol,
              "environment": environment(args.power, args.gpu),
              "cpu_update_profiles": sessions, "display_frames": frames,
              "warning": "CPU update duration/idle intervals are not display FPS; "
                         "manual trace provenance and active window require operator verification"}
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(result, stream, indent=2, ensure_ascii=False, allow_nan=False)
    return 0


def csv_choices(value, options):
    parts = value.split(",")
    if not parts or len(set(parts)) != len(parts) or not set(parts) <= set(options):
        raise argparse.ArgumentTypeError(f"choose unique comma-separated values: {options}")
    return parts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("run")
    p.add_argument("--repo", type=Path, default=ROOT)
    p.add_argument("--candidate", default="HEAD")
    p.add_argument("--base", help="explicit baseline commit/ref; omit for absolute measurement")
    p.add_argument("--output", type=Path, required=True, help="new report directory")
    p.add_argument("--scales", type=lambda s: [SCALES.index(x) for x in csv_choices(s, SCALES)],
                   default=[0, 1, 2])
    p.add_argument("--cases", type=lambda s: csv_choices(s, CASES), default=list(CASES))
    p.add_argument("--samples", type=int, default=25)
    p.add_argument("--warmups", type=int, default=3)
    p.add_argument("--blocks", type=int, default=4)
    p.add_argument("--timeout", type=int, default=180)
    p.add_argument("--gate", action="store_true")
    p.add_argument("--startup", type=int, default=0, help="GUI launches per revision (real desktop)")
    p.add_argument("--software", action="store_true")
    u = sub.add_parser("ui")
    u.add_argument("--profiles", type=Path, nargs="+", required=True)
    u.add_argument("--presentmon", type=Path)
    u.add_argument("--application", default="NODES3D.exe")
    u.add_argument("--swapchain")
    u.add_argument("--revision", required=True)
    u.add_argument("--fixture", required=True)
    u.add_argument("--protocol", required=True)
    u.add_argument("--output", type=Path, required=True)
    for item in (p, u):
        item.add_argument("--power", help="AC/battery, power mode, thermal state")
        item.add_argument("--gpu", help="actual adapter/backend/driver; not inferred from GPU listing")
    args = parser.parse_args()
    if args.command == "run":
        if not (1 <= args.samples <= 201 and 0 <= args.warmups <= 20
                and 1 <= args.blocks <= 20 and 1 <= args.timeout <= 900
                and 0 <= args.startup <= 100):
            parser.error("out-of-range measurement counts")
        if args.gate and (not args.base or args.blocks < 2 or args.samples < 5
                          or args.warmups < 1):
            parser.error("gate requires base, >=2 blocks, >=5 samples and warmup")
        return run(args)
    return ui_report(args)


if __name__ == "__main__":
    sys.exit(main())
