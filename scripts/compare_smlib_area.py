"""Optional differential check against the NVIDIA SMLib Python bindings.

Run from the repository root with usd-brep and Cargo available. No app dependency.
Timings compare different implementation scopes; they are not speedup ratios.
"""
import importlib.metadata
import json
import math
import statistics
import subprocess
import time

from usd_brep import primitives


def sample(fn):
    area = fn()
    timings = []
    for _ in range(31):
        start = time.perf_counter_ns()
        fn()
        timings.append((time.perf_counter_ns() - start) / 1000)
    return area, statistics.median(timings)


def main():
    plane = primitives.create_plane((1000.0, -200.0, 30.0), 3.0, 4.0)
    cylinder = primitives.create_cylinder((0.0, 0.0, 0.0), 3.0, 5.0)
    # Query the already-built bodies; avoid timing primitive construction.
    def area(body):
        return sum(face.area() for face in body.faces())

    references = {
        "plane": sample(lambda: area(plane)),
        "quarter_cylinder": sample(lambda: (area(cylinder) - 18.0 * math.pi) / 4.0),
    }
    analytic = {"plane": 12.0, "quarter_cylinder": 7.5 * math.pi}
    probe = subprocess.run(
        ["cargo", "run", "--release", "--locked", "-p", "solidcraft-geom",
         "--example", "smlib_area_probe"],
        check=True, capture_output=True, text=True, timeout=600,
    )
    rust = json.loads(probe.stdout)
    if {row["case"] for row in rust} != set(references) or len(rust) != len(references):
        raise RuntimeError("missing or duplicate comparison cases")
    rows = []
    ok = True
    for row in rust:
        name = row["case"]
        cpp, cpp_us = references[name]
        expected = analytic[name]
        passed = (
            math.isclose(row["area"], expected, rel_tol=1e-8, abs_tol=1e-9)
            and math.isclose(cpp, expected, rel_tol=1e-5, abs_tol=1e-8)
            and math.isclose(row["area"], cpp, rel_tol=1e-5, abs_tol=1e-8)
        )
        rows.append(dict(row, smlib_area=cpp, smlib_median_us=cpp_us,
                         analytic_area=expected, passed=passed))
        ok = ok and passed
    print(json.dumps({"usd_brep_version": importlib.metadata.version("usd-brep"),
                      "timings_are_not_equivalent_workloads": True,
                      "results": rows}, indent=2, allow_nan=False))
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
