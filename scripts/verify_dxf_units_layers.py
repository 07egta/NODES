#!/usr/bin/env python3
"""Independent planar DXF units/layer/polyline contracts; no native CAD mapping."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

import ezdxf

# Same physical dimensions for known units; unknown units are intentionally raw.
CASES = [(4, 1.0), (1, 25.4), (6, 1000.0), (0, 1.0), (None, 1.0)]


def pairs(path):
    lines = path.read_bytes().decode("utf-8-sig").splitlines()
    assert len(lines) % 2 == 0
    return [(int(lines[i]), lines[i + 1]) for i in range(0, len(lines), 2)]


def write_pairs(path, groups):
    path.write_bytes("".join(f"{c}\n{v}\n" for c, v in groups).encode("utf-8"))


def units(groups):
    indices = [i for i, pair in enumerate(groups) if pair == (9, "$INSUNITS")]
    assert len(indices) <= 1
    if not indices:
        return None
    code, value = groups[indices[0] + 1]
    assert code == 70
    return int(value)


def create(path, unit, scale):
    doc = ezdxf.new("R2013")
    doc.units = unit if unit is not None else 0
    # LUNITS is a display format, not a physical conversion factor.
    doc.header["$LUNITS"] = 2
    layer = doc.layers.new("CutCase", dxfattribs={"color": 3, "flags": 5})
    layer.off()
    doc.layers.new("Guide", dxfattribs={"color": 5})
    msp = doc.modelspace()
    xy = lambda x, y: (x / scale, y / scale)
    msp.add_line(xy(-3, 4), xy(0, 0), dxfattribs={"layer": "CutCase"})
    msp.add_circle(xy(3, -2), 6 / scale, dxfattribs={"layer": "Guide", "color": 2})
    msp.add_arc(xy(0, 0), 8 / scale, 30, 210)
    vertices = [(0, 0, 1, 2, 1), (4, 0, 2, 3, 0), (4, 4, 3, 4, -1)]
    points = [(*xy(x, y), s / scale, e / scale, b) for x, y, s, e, b in vertices]
    msp.add_lwpolyline(points, format="xyseb", close=True, dxfattribs={"layer": "CutCase"})
    msp.add_lwpolyline(points, format="xyseb", close=False, dxfattribs={"layer": "Guide"})
    msp.add_polyline2d(points, format="xyseb", close=True, dxfattribs={"layer": "Guide"})
    # Additional native-unsupported record: test opaque transport, not mapping.
    msp.add_ellipse(xy(8, 9), major_axis=(*xy(4, 0), 0), ratio=0.5)
    doc.saveas(path)
    if unit is None:
        groups = pairs(path)
        i = groups.index((9, "$INSUNITS"))
        del groups[i:i + 2]
        write_pairs(path, groups)


def close(actual, expected):
    assert math.isclose(actual, expected, rel_tol=1e-12, abs_tol=1e-10), (actual, expected)


def vector(actual, expected, scale):
    assert len(actual) == len(expected)
    for a, e in zip(actual, expected):
        close(float(a) * scale, e)


def verify(path, unit, scale):
    assert units(pairs(path)) == unit
    doc = ezdxf.readfile(path)
    audit = doc.audit()
    assert not audit.errors and not audit.fixes, (audit.errors, audit.fixes)
    assert doc.header["$LUNITS"] == 2
    if unit is not None:
        assert doc.units == unit
    cut = doc.layers.get("CutCase")
    assert (cut.dxf.name, cut.dxf.color, cut.dxf.flags) == ("CutCase", -3, 5)
    assert cut.is_off() and cut.is_frozen() and cut.is_locked()
    assert doc.layers.get("Guide").dxf.color == 5
    entities = list(doc.modelspace())
    assert [e.dxftype() for e in entities] == ["LINE", "CIRCLE", "ARC", "LWPOLYLINE", "LWPOLYLINE", "POLYLINE", "ELLIPSE"]
    line, circle, arc, closed, opened, classic, ellipse = entities
    assert [e.dxf.layer for e in entities] == ["CutCase", "Guide", "0", "CutCase", "Guide", "Guide", "0"]
    assert (line.dxf.color, circle.dxf.color) == (256, 2)
    vector(tuple(line.dxf.start), (-3, 4, 0), scale)
    vector(tuple(line.dxf.end), (0, 0, 0), scale)
    close((line.dxf.end - line.dxf.start).magnitude * scale, 5)
    vector(tuple(circle.dxf.center), (3, -2, 0), scale)
    close(circle.dxf.radius * scale, 6)
    vector(tuple(arc.dxf.center), (0, 0, 0), scale)
    close(arc.dxf.radius * scale, 8)
    assert (arc.dxf.start_angle, arc.dxf.end_angle) == (30, 210)
    vector(tuple(arc.start_point), (4 * math.sqrt(3), 4, 0), scale)
    vector(tuple(arc.end_point), (-4 * math.sqrt(3), -4, 0), scale)
    assert closed.closed and not opened.closed and classic.is_closed
    expected = [(0, 0, 1, 2, 1), (4, 0, 2, 3, 0), (4, 4, 3, 4, -1)]
    for points in (list(closed.get_points("xyseb")), list(opened.get_points("xyseb")),
                   [(v.dxf.location.x, v.dxf.location.y, v.dxf.start_width, v.dxf.end_width, v.dxf.bulge) for v in classic.vertices]):
        assert len(points) == len(expected)
        for p, e in zip(points, expected):
            vector(p[:4], e[:4], scale)
            close(p[4], e[4])  # dimensionless; must not be scaled
    for poly, count in ((closed, 3), (opened, 2), (classic, 3)):
        segments = list(poly.virtual_entities())
        assert [s.dxftype() for s in segments] == ["ARC", "LINE", "ARC"][:count]
        for seg, center, midpoint, radius in [(segments[0], (2, 0, 0), (2, -2, 0), 2)] + ([(segments[2], (2, 2, 0), (4, 0, 0), math.sqrt(8))] if count == 3 else []):
            vector(tuple(seg.dxf.center), center, scale)
            close(seg.dxf.radius * scale, radius)
            a = seg.dxf.start_angle
            sweep = (seg.dxf.end_angle - a) % 360
            close(sweep, 180)
            vector(tuple(next(iter(seg.vertices([a + sweep / 2])))), midpoint, scale)
    vector(tuple(ellipse.dxf.center), (8, 9, 0), scale)
    vector(tuple(ellipse.dxf.major_axis), (4, 0, 0), scale)
    close(ellipse.dxf.ratio, 0.5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--fixture-only", action="store_true")
    modes.add_argument("--binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True) if args.binary else None
    with tempfile.TemporaryDirectory() as tmp:
        for unit, scale in CASES:
            root = Path(tmp) / str(unit)
            root.mkdir()
            source = root / "source.dxf"
            create(source, unit, scale)
            verify(source, unit, scale)
            original = pairs(source)
            reference = root / "reference.dxf"
            write_pairs(reference, original)
            verify(reference, unit, scale)
            assert pairs(reference) == original
            if binary:
                report = root / "groups.json"
                rt = root / "roundtrip.dxf"
                encoded = root / "encoded.dxf"
                for command, inp, out in (("roundtrip", source, rt), ("decode", source, report), ("encode", report, encoded)):
                    subprocess.run([str(binary), command, str(inp), str(out)], check=True, timeout=60)
                assert [(g["code"], g["value"]) for g in json.loads(report.read_text(encoding="utf-8"))["groups"]] == original
                for output in (rt, encoded):
                    assert pairs(output) == original
                    verify(output, unit, scale)
            print(f"units={unit!r} groups={len(original)} passed")
    print(f"ezdxf {ezdxf.__version__}: {len(CASES)} cases; " + ("actual codec roundtrip and decode/encode passed" if binary else "independent oracle only; NODES NOT RUN"))


if __name__ == "__main__":
    main()
