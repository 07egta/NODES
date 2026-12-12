"""Optional independent OCCT/CadQuery oracle for the conical STEP exchange fixtures."""
import argparse
from math import pi, sqrt
from pathlib import Path

import cadquery as cq
import OCP
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.IFSelect import IFSelect_RetDone
from OCP.STEPControl import STEPControl_Reader


def near(label, actual, expected, tolerance):
    if not abs(actual - expected) <= tolerance:
        raise AssertionError(f"{label}: {actual} vs {expected} (+/- {tolerance})")


def verify(path, closed):
    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone or reader.TransferRoots() != 1:
        raise AssertionError(f"{path}: independent STEP read/transfer failed")
    shape = reader.OneShape()
    if not BRepCheck_Analyzer(shape).IsValid():
        raise AssertionError(f"{path}: invalid independent B-rep")
    value = cq.Shape.cast(shape)
    counts = tuple(len(items) for items in (
        value.Solids(), value.Shells(), value.Faces(), value.Edges(), value.Vertices()
    ))
    expected = (1, 1, 5, 9, 6) if closed else (0, 1, 1, 4, 4)
    if counts != expected:
        raise AssertionError(f"{path}: topology {counts} vs {expected}")
    surfaces = sorted(f.geomType() for f in value.Faces())
    expected_surfaces = ["CONE"] + (["PLANE"] * 4 if closed else [])
    if surfaces != expected_surfaces:
        raise AssertionError(f"{path}: surface types {surfaces}")
    bbox = value.BoundingBox()
    for label, actual, target in zip(
        ("xmin", "ymin", "zmin", "xmax", "ymax", "zmax"),
        (bbox.xmin, bbox.ymin, bbox.zmin, bbox.xmax, bbox.ymax, bbox.zmax),
        (11., -7., 3., 15., -1., 7.),
    ):
        near(label, actual, target, 0.002)
    area = 3 * pi * sqrt(10) + (5 * pi + 36 if closed else 0)
    near("area", value.Area(), area, area * 0.002)
    if closed:
        near("volume", value.Volume(), 14 * pi, 14 * pi * 0.002)
    print(f"{path}: valid; S/SH/F/E/V={counts}; {surfaces}; area={value.Area():.14g}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--export-dir", type=Path)
    args = parser.parse_args()
    fixture_dir = Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "step"
    print(f"OCCT {OCP.__version__}; CadQuery {cq.__version__}")
    verify(fixture_dir / "foreign-quarter-frustum-cm.step", True)
    verify(fixture_dir / "foreign-quarter-cone-sheet-cm.step", False)
    if args.export_dir is not None:
        verify(args.export_dir / "nodes-quarter-frustum.step", True)
        verify(args.export_dir / "nodes-quarter-cone-sheet.step", False)
    else:
        print("NODES exports not checked (no --export-dir supplied)")


if __name__ == "__main__":
    main()
