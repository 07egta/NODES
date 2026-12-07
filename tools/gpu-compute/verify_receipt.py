"""Independent, stdlib-only developer audit of hybrid_compute_receipt CSV.

No application runtime dependency; no GPU access. A valid receipt is not
physical hardware attestation and does not independently rerun the shader.
"""

import argparse
import csv
import hashlib
import io
import json
import math
import re
import statistics
import sys
from pathlib import Path

COUNTS = (1, 63, 64, 65, 4096, 65536)
BUDGET = 8 * 1024 * 1024
MAX_FILE = 1024 * 1024
MAX_NS = 45_000_000_000
HEADER = (
    "mode,adapter,device_type,backend,driver,driver_info,vendor_id,device_id,"
    "init_status,preset,count,phase,pair,cpu_only_wall_ns,cpu_reference_ns,"
    "gpu_dispatch_readback_ns,validation_ns,gpu_attempt_end_to_end_ns,init_ns,"
    "cold_init_plus_attempt_ns,actual_backend,independent_max_abs_error,"
    "logical_buffer_bytes,budget_bytes,successful_upload_payload_bytes,"
    "successful_download_payload_bytes,auto_route"
).split(",")
ADAPTER = tuple(HEADER[1:8])
GPU_FIELDS = tuple(HEADER[15:20]) + tuple(HEADER[24:26])


def require(condition, message):
    if not condition:
        raise ValueError(message)


def uint(value, field, maximum=MAX_NS):
    require(re.fullmatch(r"[0-9]{1,20}", value) is not None,
            f"invalid unsigned integer: {field}")
    number = int(value)
    require(number <= maximum, f"out of range: {field}")
    return number


def median(values):
    return int(statistics.median(values))


def validate(data, *, expect, source_sha, build, exit_code):
    require(exit_code == 0, "producer exit status was not zero")
    require(expect in ("cpu", "dx12", "vulkan"), "invalid expected mode")
    require(build in ("debug", "release"), "invalid build kind")
    require(re.fullmatch(r"[0-9a-f]{40}", source_sha) is not None,
            "expected full lowercase source SHA")
    require(0 < len(data) <= MAX_FILE, "empty or oversized receipt")
    reader = csv.reader(io.StringIO(data.decode("utf-8-sig"), newline=""), strict=True)
    require(next(reader, None) == HEADER, "unknown receipt header")
    rows = []
    for cells in reader:
        require(len(rows) < len(COUNTS) * 6, "extra receipt rows")
        require(len(cells) == len(HEADER), "wrong column count")
        require(not any("\n" in x or "\r" in x or "\0" in x for x in cells),
                "embedded line break or NUL")
        rows.append(dict(zip(HEADER, cells)))
    require(len(rows) == len(COUNTS) * 6, "incomplete receipt")
    preset = rows[0]["preset"]
    require(bool(preset), "missing preset")
    identity = {k: rows[0][k] for k in ADAPTER}
    is_gpu = expect != "cpu"
    if is_gpu:
        require(bool(identity["adapter"]), "missing adapter name")
        require(identity["device_type"] in ("IntegratedGpu", "DiscreteGpu"),
                "non-hardware-class adapter")
        require(identity["backend"] == {"dx12": "Dx12", "vulkan": "Vulkan"}[expect],
                "wrong adapter backend")
        for field in ("vendor_id", "device_id"):
            uint(identity[field], field, 2**32 - 1)
    else:
        require(not any(identity.values()), "CPU receipt carries adapter metadata")

    groups = []
    for index, count in enumerate(COUNTS):
        group = rows[index * 6:(index + 1) * 6]
        cpu, gpu, dispatch, reference, validation, errors = [], [], [], [], [], []
        init = cold_total = None
        logical = 64 * count + 64 if is_gpu else 0
        upload, download = (32 * count + 64, 16 * count) if is_gpu else (None, None)
        for pair, row in enumerate(group):
            require(row["mode"] == "--" + expect, "mixed or unexpected mode")
            require(row["preset"] == preset, "mixed presets")
            require(all(row[k] == v for k, v in identity.items()),
                    "adapter/driver changed between samples")
            require(uint(row["count"], "count", max(COUNTS)) == count
                    and uint(row["pair"], "pair", 5) == pair
                    and row["phase"] == ("cold" if pair == 0 else "warm"),
                    "missing, duplicate or out-of-order fixture/pair")
            require(uint(row["budget_bytes"], "budget", BUDGET) == BUDGET
                    and uint(row["logical_buffer_bytes"], "logical", BUDGET) == logical,
                    "incorrect logical allocation/budget")
            error = float(row["independent_max_abs_error"])
            # Coarse envelope only: actual per-component checks are producer-side.
            # |x|<=16, |y|<=21, |z|<=3.5, coefficients <=16, tolerance <=0.00684.
            require(math.isfinite(error) and 0 <= error <= 0.007,
                    "nonfinite or out-of-envelope reported error")
            errors.append(error)
            cpu.append(uint(row["cpu_only_wall_ns"], "CPU wall"))
            reference.append(uint(row["cpu_reference_ns"], "reference wall"))
            if is_gpu:
                require(row["actual_backend"] == "GpuVerified"
                        and row["init_status"] == "hardware_class_adapter",
                        "GPU fallback or initialization failure")
                gpu.append(uint(row["gpu_attempt_end_to_end_ns"], "GPU wall"))
                dispatch.append(uint(row["gpu_dispatch_readback_ns"], "dispatch wall"))
                validation.append(uint(row["validation_ns"], "validation wall"))
                require(reference[-1] + dispatch[-1] + validation[-1] <= gpu[-1],
                        "GPU phase durations exceed end-to-end time")
                require(uint(row["successful_upload_payload_bytes"], "upload", BUDGET) == upload
                        and uint(row["successful_download_payload_bytes"], "download", BUDGET) == download,
                        "wrong successful transfer payload")
                if pair == 0:
                    init = uint(row["init_ns"], "initialization")
                    cold_total = uint(row["cold_init_plus_attempt_ns"], "cold total")
                    require(cold_total == init + gpu[-1], "wrong cold total")
                else:
                    require(not row["init_ns"] and not row["cold_init_plus_attempt_ns"],
                            "warm row contains cold initialization")
            else:
                require(row["actual_backend"] == "Cpu" and row["init_status"] == "cpu_requested",
                        "CPU-only receipt has unexpected backend/status")
                require(not any(row[k] for k in GPU_FIELDS), "CPU-only row has GPU evidence")
                require(reference[-1] <= cpu[-1], "CPU reference exceeds wall time")
        c = median(cpu[1:])
        g = median(gpu[1:]) if is_gpu else None
        if not is_gpu:
            route = "CpuForced"
        elif not c or not g:
            route = "CpuUnmeasured"
        else:
            route = "GpuMeasured" if g * 5 <= c * 4 else "CpuNotFaster"
        require(all(row["auto_route"] == route for row in group),
                "reported Auto route disagrees with warm median policy")
        groups.append({
            "count": count, "warm_pairs": 5, "auto_route": route,
            "cold_cpu_ns": cpu[0], "cold_gpu_attempt_ns": gpu[0] if is_gpu else None,
            "gpu_init_ns": init, "cold_init_plus_attempt_ns": cold_total,
            "warm_cpu_median_ns": c, "warm_gpu_median_ns": g,
            "warm_cpu_range_ns": [min(cpu[1:]), max(cpu[1:])],
            "warm_gpu_range_ns": [min(gpu[1:]), max(gpu[1:])] if is_gpu else None,
            "warm_reference_median_ns": median(reference[1:]),
            "warm_dispatch_readback_median_ns": median(dispatch[1:]) if is_gpu else None,
            "warm_validation_median_ns": median(validation[1:]) if is_gpu else None,
            "warm_cpu_over_gpu_ratio": c / g if g and c else None,
            "reported_max_abs_error": max(errors), "logical_buffer_bytes": logical,
            "estimated_upload_bytes_per_attempt": upload,
            "estimated_download_bytes_per_attempt": download,
        })
    return {
        "schema_version": 1, "classification": "gpu_receipt_validated" if is_gpu else "cpu_only",
        "source_sha_reported": source_sha, "build_reported": build,
        "producer_exit_code_reported": exit_code, "receipt_sha256": hashlib.sha256(data).hexdigest(),
        "mode": expect, "preset": preset, "adapter": identity if is_gpu else None,
        "physical_hardware_attested": False, "physical_vram_bytes": None,
        "peak_process_rss_bytes": None, "power_watts": None,
        "groups": groups,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receipt", type=Path)
    parser.add_argument("--expect", required=True, choices=("cpu", "dx12", "vulkan"))
    parser.add_argument("--source-sha", required=True)
    parser.add_argument("--build", required=True, choices=("debug", "release"))
    parser.add_argument("--exit-code", required=True, type=int)
    args = parser.parse_args()
    try:
        with args.receipt.open("rb") as stream:
            data = stream.read(MAX_FILE + 1)
        summary = validate(data, expect=args.expect, source_sha=args.source_sha,
                           build=args.build, exit_code=args.exit_code)
        print(json.dumps(summary, indent=2, ensure_ascii=True, allow_nan=False))
    except (OSError, ValueError, csv.Error) as error:
        print(f"receipt rejected: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
