#!/usr/bin/env python3
"""Independent DXF OCS/block geometry contract; dev-only ezdxf reference."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

import ezdxf
from ezdxf.disassemble import recursive_decompose

TOL = 1e-9  # mm, fixture document $INSUNITS = 4
Z_NEAR = math.sqrt(1 - (1 / 128) ** 2)
Z_EDGE = math.sqrt(1 - (1 / 64) ** 2)
Z_FAR = math.sqrt(1 - (1 / 32) ** 2)
ROOT3 = math.sqrt(3)
# Insertion point followed by directed endpoints of local X, Y, Z marker lines.
# Hand-derived from the published OCS basis and affine composition, not ezdxf output.
EXPECTED = {
    "DEFAULT": ((10, 20, 30), (12, 20, 30), (10, 23, 30), (10, 20, 34)),
    "MIRROR": ((10, -5, 7), (10, -9, 7), (1, -5, 7), (10, -5, 9)),
    "TILT": ((-5, -0.6, 9.2), (-5, -3.8, 11.6), (-3.5, -0.6, 9.2), (-5, 6.6, 18.8)),
    "NEG_Z": ((-2, 3, -4), (-4, 3, -4), (-2, 6, -4), (-2, 3, -8)),
    "NEAR": ((0, 0, 0), (2 * Z_NEAR, 0, -2 / 128), (0, 3, 0), (4 / 128, 0, 4 * Z_NEAR)),
    "EDGE": ((0, 0, 0), (0, 2, 0), (-3 * Z_EDGE, 0, 3 / 64), (4 / 64, 0, 4 * Z_EDGE)),
    "FAR": ((0, 0, 0), (0, 2, 0), (-3 * Z_FAR, 0, 3 / 32), (4 / 32, 0, 4 * Z_FAR)),
    "ANGLE": ((-3, 4, 2), (-3 + 2 * ROOT3, 6, 2), (-4.5, 4 + 1.5 * ROOT3, 2), (-3, 4, 6)),
    "NESTED": ((106, 14, -4), (114, 14, -4), (106, 20, -4), (106, 14, 4)),
}


def create_fixture(path):
    doc = ezdxf.new("R2013")
    doc.units = 4
    for name in EXPECTED:
        doc.layers.new(name)
    base = (1, 2, 3)
    part = doc.blocks.new("TRIAD", base_point=base)
    for color, end in enumerate(((3, 2, 3), (1, 5, 3), (1, 2, 7)), 1):
        part.add_line(base, end, dxfattribs={"color": color})
    outer = doc.blocks.new("OUTER", base_point=(4, 5, 6))
    outer.add_blockref("TRIAD", (7, 8, 9), dxfattribs={"rotation": 90, "xscale": 2})
    msp = doc.modelspace()

    def insert(layer, point, block="TRIAD", **attributes):
        msp.add_blockref(block, point, dxfattribs={"layer": layer, **attributes})

    insert("DEFAULT", (10, 20, 30))
    insert("MIRROR", (10, -5, 7), rotation=90, xscale=-2, yscale=3, zscale=0.5)
    insert("TILT", (5, 6, 7), rotation=90, xscale=2, yscale=0.5, zscale=3, extrusion=(0, 0.6, 0.8))
    insert("NEG_Z", (2, 3, 4), extrusion=(0, 0, -1))
    insert("NEAR", (0, 0, 0), extrusion=(1 / 128, 0, Z_NEAR))
    insert("EDGE", (0, 0, 0), extrusion=(1 / 64, 0, Z_EDGE))
    insert("FAR", (0, 0, 0), extrusion=(1 / 32, 0, Z_FAR))
    insert("ANGLE", (-3, 4, 2), rotation=30, xscale=2)
    insert("NESTED", (100, 20, -10), "OUTER", rotation=-90, xscale=2, yscale=2, zscale=2)
    attrs = {"extrusion": (0, 0.6, 0.8)}
    msp.add_circle((5, 6, 7), 2, dxfattribs=attrs)
    msp.add_arc((5, 6, 7), 2, 0, 90, dxfattribs=attrs)
    msp.add_lwpolyline([(5, 6), (7, 6), (5, 9)], dxfattribs={**attrs, "elevation": 7})
    msp.add_line((5, 6, 7), (7, 8, 9), dxfattribs=attrs)
    doc.saveas(path)


def require(condition, label):
    if not condition:
        raise AssertionError(label)


def pairs(path):
    lines = path.read_bytes().decode("utf-8-sig").splitlines()
    require(len(lines) % 2 == 0, "odd number of group lines")
    return [(int(lines[i]), lines[i + 1]) for i in range(0, len(lines), 2)]


def verify(path):
    doc = ezdxf.readfile(path)
    audit = doc.audit()
    require(not audit.errors and not audit.fixes, f"audit: {audit.errors!r}, {audit.fixes!r}")
    require(doc.units == 4, "fixture units changed")
    errors = []

    def point(actual, expected, label):
        error = math.dist(actual, expected)
        require(math.isfinite(error) and error <= TOL, f"{label}: {tuple(actual)} != {expected}, error={error}")
        errors.append(error)

    point(doc.blocks.get("TRIAD").block.dxf.base_point, (1, 2, 3), "TRIAD base")
    point(doc.blocks.get("OUTER").block.dxf.base_point, (4, 5, 6), "OUTER base")
    msp = doc.modelspace()
    inserts = list(msp.query("INSERT"))
    require(len(inserts) == len(EXPECTED), "unexpected insert count")
    require({i.dxf.layer for i in inserts} == set(EXPECTED), "unexpected insert labels")
    for ins in inserts:
        case = ins.dxf.layer
        expected = EXPECTED[case]
        lines = list(recursive_decompose([ins]))
        require(len(lines) == 3 and all(e.dxftype() == "LINE" for e in lines), case + ": lost marker lines")
        require({e.dxf.color for e in lines} == {1, 2, 3}, case + ": lost marker IDs")
        for line in lines:
            point(line.dxf.start, expected[0], case + " start")
            point(line.dxf.end, expected[line.dxf.color], case + " end")
    # Different entity types store coordinates in different systems, even with the same normal.
    require(len(msp) == len(EXPECTED) + 4, "unexpected modelspace entity count")
    circle = msp.query("CIRCLE")[0]
    point(circle.ocs().to_wcs(circle.dxf.center), (-5, -0.6, 9.2), "CIRCLE center")
    require(circle.dxf.radius == 2, "CIRCLE radius")
    for actual, expected in zip(circle.vertices([0, 90]), ((-7, -0.6, 9.2), (-5, -2.2, 10.4)), strict=True):
        point(actual, expected, "CIRCLE vertex")
    arc = msp.query("ARC")[0]
    point(arc.start_point, (-7, -0.6, 9.2), "ARC start")
    point(arc.end_point, (-5, -2.2, 10.4), "ARC end")
    for actual, expected in zip(msp.query("LWPOLYLINE")[0].vertices_in_wcs(), ((-5, -0.6, 9.2), (-7, -0.6, 9.2), (-5, -3, 11)), strict=True):
        point(actual, expected, "LWPOLYLINE vertex")
    line = msp.query("LINE")[0]
    point(line.dxf.start, (5, 6, 7), "WCS LINE start")
    point(line.dxf.end, (7, 8, 9), "WCS LINE end")
    print(f"{path.name}: {len(errors)} points, max error={max(errors):.16g} mm, tol={TOL:g} mm")
    return max(errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--fixture-only", action="store_true")
    mode.add_argument("--binary", type=Path, help="built nodes-dxf executable")
    parser.add_argument("--write-fixture", type=Path, help="copy source DXF to a new path")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "source.dxf"
        create_fixture(source)
        original = pairs(source)
        verify(source)
        if args.write_fixture:
            with args.write_fixture.open("xb") as output:
                output.write(source.read_bytes())
        if args.fixture_only:
            print(f"ezdxf {ezdxf.__version__}; {len(original)} groups; NODES NOT RUN")
            return
        binary = args.binary.resolve(strict=True)

        def run(command, src, dst):
            subprocess.run([str(binary), command, str(src), str(dst)], check=True, timeout=60)

        roundtrip, decoded, encoded = (root / p for p in ("roundtrip.dxf", "groups.json", "encoded.dxf"))
        run("roundtrip", source, roundtrip)
        run("decode", source, decoded)
        groups = json.loads(decoded.read_text(encoding="utf-8"))["groups"]
        require([(g["code"], g["value"]) for g in groups] == original, "decode group order/value loss")
        run("encode", decoded, encoded)
        for path in (roundtrip, encoded):
            require(pairs(path) == original, path.name + ": group order/value loss")
            verify(path)
        print(f"ezdxf {ezdxf.__version__}; {len(original)} groups; NODES text transport verified (not native geometry)")


if __name__ == "__main__":
    main()
