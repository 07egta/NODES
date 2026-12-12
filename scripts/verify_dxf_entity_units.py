#!/usr/bin/env python3
"""Independent planar DXF entity, layer and unit matrix; optional actual CLI."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

import ezdxf


UNITS = (None, 0, 1, 4, 6)
VERTICES = [(0, 0, 0.25, 0.5, 0), (0, 3, 0.5, 0.75, 0), (4, 0, 1, 1.5, -1)]
POINTS3D = [(1, 2, 3), (-4, 5, 6), (7, -8, 9)]
LAYER = "CUT_\u52a0\u5de5"


def pairs(path):
    lines = path.read_bytes().decode("utf-8-sig").splitlines()
    assert len(lines) % 2 == 0
    return [(int(lines[i]), lines[i + 1]) for i in range(0, len(lines), 2)]


def write_pairs(path, groups):
    path.write_bytes("".join(f"{code}\n{value}\n" for code, value in groups).encode("utf-8"))


def units_indices(groups):
    return [i for i, group in enumerate(groups) if group == (9, "$INSUNITS")]


def create_fixture(path, units):
    doc = ezdxf.new("R2013", setup=True)
    doc.units = 0 if units is None else units
    layer = doc.layers.new(LAYER, dxfattribs={"color": 5, "linetype": "DASHED", "plot": 0})
    layer.off()
    layer.freeze()
    layer.lock()
    doc.layers.new("REFERENCE", dxfattribs={"color": 2})
    msp = doc.modelspace()
    msp.add_line((1.25, -2.5, 3.75), (-4.5, 5.25, -6.125), dxfattribs={"layer": LAYER})
    msp.add_circle((-2, 5, 9), 2.5, dxfattribs={"layer": "REFERENCE"})
    msp.add_arc((10, -2, 3), 4, 270, 0, dxfattribs={"layer": LAYER})
    for closed in (False, True):
        msp.add_lwpolyline(VERTICES, format="xyseb", close=closed,
                           dxfattribs={"layer": LAYER, "elevation": 7})
    msp.add_polyline3d(POINTS3D, close=True, dxfattribs={"layer": "REFERENCE"})
    doc.saveas(path)
    if units is None:
        groups = pairs(path)
        index, = units_indices(groups)
        assert groups[index + 1][0] == 70
        del groups[index:index + 2]
        write_pairs(path, groups)


def point(actual, expected):
    assert len(actual) == len(expected)
    assert math.dist(actual, expected) <= 1e-10, (actual, expected)


def verify(path, units):
    groups = pairs(path)
    indices = units_indices(groups)
    if units is None:
        assert not indices
    else:
        index, = indices
        assert groups[index + 1][0] == 70 and int(groups[index + 1][1]) == units
    doc = ezdxf.readfile(path)
    audit = doc.audit()
    assert not audit.errors and not audit.fixes, (audit.errors, audit.fixes)
    if units is not None:
        assert doc.units == units
    layer = doc.layers.get(LAYER)
    assert layer.dxf.color == -5 and layer.dxf.flags & 5 == 5
    assert layer.is_off() and layer.is_frozen() and layer.is_locked()
    assert layer.dxf.linetype == "DASHED" and layer.dxf.plot == 0
    assert doc.layers.get("REFERENCE").dxf.color == 2
    msp = doc.modelspace()
    assert [e.dxftype() for e in msp] == ["LINE", "CIRCLE", "ARC", "LWPOLYLINE", "LWPOLYLINE", "POLYLINE"]
    assert [e.dxf.layer for e in msp] == [LAYER, "REFERENCE", LAYER, LAYER, LAYER, "REFERENCE"]
    line, circle, arc, opened, closed, legacy = list(msp)
    point(line.dxf.start, (1.25, -2.5, 3.75))
    point(line.dxf.end, (-4.5, 5.25, -6.125))
    assert line.dxf.color == 256
    point(circle.dxf.center, (-2, 5, 9))
    assert circle.dxf.radius == 2.5
    point(arc.dxf.center, (10, -2, 3))
    assert (arc.dxf.radius, arc.dxf.start_angle, arc.dxf.end_angle) == (4, 270, 0)
    point(arc.start_point, (10, -6, 3))
    point(arc.end_point, (14, -2, 3))
    for poly in (opened, closed):
        assert poly.dxf.elevation == 7
        assert [tuple(p) for p in poly.get_points("xyseb")] == VERTICES
    assert not opened.closed and closed.closed
    assert [e.dxftype() for e in opened.virtual_entities()] == ["LINE", "LINE"]
    parts = list(closed.virtual_entities())
    assert [e.dxftype() for e in parts] == ["LINE", "LINE", "ARC"]
    # Negative closing bulge: the clockwise segment from (4,0) to (0,0)
    # is represented by a reversed, CCW semicircle in ezdxf's virtual ARC.
    closing = parts[-1]
    point(closing.dxf.center, (2, 0, 7))
    assert math.isclose(closing.dxf.radius, 2, abs_tol=1e-10)
    point(closing.start_point, (0, 0, 7))
    point(closing.end_point, (4, 0, 7))
    point(next(iter(closing.vertices([270]))), (2, -2, 7))
    assert legacy.is_3d_polyline and legacy.is_closed
    assert legacy.dxf.flags & 9 == 9
    assert [tuple(v.dxf.location) for v in legacy.vertices] == POINTS3D
    return groups


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--fixture-only", action="store_true")
    mode.add_argument("--binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True) if args.binary else None
    total = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for units in UNITS:
            case = root / str(units)
            case.mkdir()
            source = case / "source.dxf"
            create_fixture(source, units)
            expected = verify(source, units)
            reference = case / "reference.dxf"
            write_pairs(reference, expected)
            assert verify(reference, units) == expected
            if binary:
                roundtrip = case / "roundtrip.dxf"
                decoded = case / "decoded.json"
                encoded = case / "encoded.dxf"
                for command, src, dst in (("roundtrip", source, roundtrip), ("decode", source, decoded), ("encode", decoded, encoded)):
                    subprocess.run([str(binary), command, str(src), str(dst)], check=True, timeout=60)
                actual = json.loads(decoded.read_text(encoding="utf-8"))["groups"]
                assert [(g["code"], g["value"]) for g in actual] == expected
                assert verify(roundtrip, units) == expected
                assert verify(encoded, units) == expected
            print(f"INSUNITS={units}: 6 entities, {len(expected)} groups; passed")
            total += len(expected)
    label = "NODES CLI verified" if binary else "NODES NOT RUN"
    print(f"ezdxf {ezdxf.__version__}: {len(UNITS)} cases, {total} input groups; {label}")


if __name__ == "__main__":
    main()
