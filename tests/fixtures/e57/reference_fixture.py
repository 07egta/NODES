#!/usr/bin/env python3
"""Opt-in E57 reference fixture; not a NODES codec or runtime dependency."""
import argparse
import json
import math
from pathlib import Path

FIXTURE = Path(__file__).with_name("three_scans_expected.json")
XYZ = ("cartesianX", "cartesianY", "cartesianZ")
RGB = ("colorRed", "colorGreen", "colorBlue")


def matrix(q):
    w, x, y, z = q
    if not math.isclose(sum(v*v for v in q), 1.0, abs_tol=1e-12):
        raise ValueError("not a unit quaternion")
    return (
        (1-2*(y*y+z*z), 2*(x*y-w*z), 2*(x*z+w*y)),
        (2*(x*y+w*z), 1-2*(x*x+z*z), 2*(y*z-w*x)),
        (2*(x*z-w*y), 2*(y*z+w*x), 1-2*(x*x+y*y)),
    )


def verify_oracle(scans):
    count = 0
    error = 0.0
    assert [s["id"] for s in scans] == ["A", "B", "C"]
    for s in scans:
        n = len(s["local_xyz_m"])
        assert n == len(s["world_xyz_m"])
        for field in ("intensity", "rgb"):
            assert s[field] is None or len(s[field]) == n
        for local, world in zip(s["local_xyz_m"], s["world_xyz_m"]):
            actual = [
                sum(a*b for a, b in zip(row, local)) + t
                for row, t in zip(matrix(s["rotation_wxyz"]), s["translation_m"])
            ]
            error = max(error, *(abs(a-b) for a, b in zip(actual, world)))
            count += 1
    assert count == 8 and error <= 1e-12
    print(f"Analytic oracle: {count} points, max component error {error:.3g} m")


def generate(path, scans, np, pye57):
    if path.exists():
        raise FileExistsError(path)
    with pye57.E57(str(path), mode="w") as out:
        for s in scans:
            xyz = np.asarray(s["local_xyz_m"], dtype=np.float64)
            data = {k: xyz[:, i].copy() for i, k in enumerate(XYZ)}
            data["cartesianInvalidState"] = np.zeros(len(xyz), dtype=np.uint8)
            if s["intensity"] is not None:
                data["intensity"] = np.asarray(s["intensity"], dtype=np.float32)
            if s["rgb"] is not None:
                rgb = np.asarray(s["rgb"], dtype=np.uint8)
                data.update({k: rgb[:, i].copy() for i, k in enumerate(RGB)})
            out.write_scan_raw(
                data,
                rotation=np.asarray(s["rotation_wxyz"], dtype=np.float64),
                translation=np.asarray(s["translation_m"], dtype=np.float64),
            )


def verify_file(path, scans, np, pye57):
    with pye57.E57(str(path)) as reader:
        assert reader.scan_count == len(scans)
        for i, s in enumerate(scans):
            header = reader.get_header(i)
            raw = reader.read_scan_raw(i)
            assert header.point_count == len(s["local_xyz_m"])
            np.testing.assert_allclose(
                header.translation, s["translation_m"], rtol=0, atol=1e-8
            )
            np.testing.assert_allclose(
                header.rotation_matrix, matrix(s["rotation_wxyz"]),
                rtol=0, atol=1e-8,
            )
            np.testing.assert_allclose(
                np.column_stack([raw[k] for k in XYZ]),
                s["local_xyz_m"], rtol=0, atol=1e-6,
            )
            if "cartesianInvalidState" in raw:
                np.testing.assert_array_equal(raw["cartesianInvalidState"], 0)
            if s["intensity"] is None:
                assert "intensity" not in raw
            else:
                np.testing.assert_allclose(
                    raw["intensity"], s["intensity"], rtol=0, atol=1e-6
                )
            if s["rgb"] is None:
                assert not any(k in raw for k in RGB)
            else:
                np.testing.assert_array_equal(
                    np.column_stack([raw[k] for k in RGB]), s["rgb"]
                )
            world = reader.read_scan(i, ignore_missing_fields=True)
            np.testing.assert_allclose(
                np.column_stack([world[k] for k in XYZ]),
                s["world_xyz_m"], rtol=0, atol=1e-6,
            )
    print("Reference E57: 3 scans / 8 points; local/world XYZ, pose, raw attributes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--oracle-only", action="store_true")
    group.add_argument("--generate", type=Path)
    group.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if not __debug__:
        raise RuntimeError("Run without -O so fixture assertions are enabled")
    fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))
    assert fixture["schema"] == 1 and fixture["coordinate_unit"] == "m"
    scans = fixture["scans"]
    verify_oracle(scans)
    if args.oracle_only:
        return
    import numpy as np
    import pye57
    if args.generate is not None:
        generate(args.generate, scans, np, pye57)
    verify_file(args.generate or args.verify, scans, np, pye57)


if __name__ == "__main__":
    main()
