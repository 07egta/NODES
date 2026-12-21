#!/usr/bin/env python3
"""Independent DXF coordinate contract; ezdxf is a dev-only oracle, not NODES."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

import ezdxf

TOL = 1e-10  # absolute distance in the fixture's drawing units (mm)
BASE = (1, 2, 3)
START = (2, 4, 6)
END = (-1, 3, 4)
TILT = (0, 0.6, 0.8)
# Hand-derived results: subtract BASE, scale, rotate, add OCS insertion,
# and apply the arbitrary-axis basis. Never derive expected points from ezdxf.
CASES = {
    "DEFAULT": ({}, ((11, 22, 33), (8, 21, 31))),
    "ROTATE_SCALE": ({"rotation": 90, "xscale": 2, "yscale": 3, "zscale": 4},
                     ((4, 22, 42), (7, 16, 34))),
    "REFLECT": ({"rotation": -90, "xscale": -2, "yscale": 3, "zscale": -4},
                ((16, 22, 18), (13, 16, 26))),
    "NEG_NORMAL": ({"rotation": 90, "xscale": 2, "yscale": 3, "zscale": 4,
                    "extrusion": (0, 0, -1)}, ((-4, 22, -42), (-7, 16, -34))),
    "TILT": ({"rotation": 90, "xscale": 2, "yscale": 3, "zscale": 4,
              "extrusion": TILT}, ((-4, 7.6, 46.8), (-7, 7.6, 36.8))),
    "MIRROR_X": ({"xscale": -1}, ((9, 22, 33), (12, 21, 31))),
}


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def fixture(path):
    doc = ezdxf.new("R2013")
    doc.units = 4
    block = doc.blocks.new("PART", base_point=BASE)
    block.add_line(START, END)
    assembly = doc.blocks.new("ASSEMBLY", base_point=(3, 4, 5))
    assembly.add_blockref("PART", (7, 8, 9), dxfattribs={
        "rotation": 90, "xscale": 2, "yscale": 3, "zscale": 4})
    msp = doc.modelspace()
    for name, (attrs, _) in CASES.items():
        doc.layers.new(name)
        msp.add_blockref("PART", (10, 20, 30), dxfattribs={"layer": name, **attrs})
    doc.layers.new("NESTED")
    msp.add_blockref("ASSEMBLY", (20, 30, 40), dxfattribs={
        "layer": "NESTED", "rotation": -90, "yscale": 2})
    # A LINE uses WCS even with a non-default extrusion; a CIRCLE uses OCS.
    msp.add_line((4, 22, 42), (7, 16, 34), dxfattribs={"extrusion": TILT})
    msp.add_circle((4, 22, 42), 2, dxfattribs={"extrusion": TILT})
    for x in (1 / 128, 1 / 64):
        msp.add_circle((2, 3, 4), 1, dxfattribs={
            "extrusion": (x, 0, math.sqrt(1 - x*x))})
    doc.saveas(path)


def pairs(path):
    lines = path.read_bytes().decode("utf-8-sig").splitlines()
    require(len(lines) % 2 == 0, "incomplete group")
    return [(int(lines[i]), lines[i+1]) for i in range(0, len(lines), 2)]


def verify(path):
    doc = ezdxf.readfile(path)
    audit = doc.audit()
    require(not audit.errors and not audit.fixes, f"audit: {audit.errors}, {audit.fixes}")
    require(doc.units == 4, "drawing units changed")
    msp = doc.modelspace()
    errors = {}

    def point(label, actual, expected):
        error = math.dist(tuple(actual), expected)
        require(math.isfinite(error) and error <= TOL, f"{label}: {actual} != {expected}, error={error}")
        errors[label] = error

    point("part-base", doc.blocks.get("PART").block.dxf.base_point, BASE)
    point("assembly-base", doc.blocks.get("ASSEMBLY").block.dxf.base_point, (3, 4, 5))
    refs = list(msp.query("INSERT"))
    require(len(refs) == len(CASES) + 1, "INSERT count")
    by_layer = {ref.dxf.layer: ref for ref in refs}
    require(set(by_layer) == set(CASES) | {"NESTED"}, "INSERT layers")
    for name, (attrs, expected) in CASES.items():
        ref = by_layer[name]
        require(ref.dxf.name == "PART", name + " block name")
        point(name + "/raw-insert", ref.dxf.insert, (10, 20, 30))
        for key in ("xscale", "yscale", "zscale", "rotation"):
            require(getattr(ref.dxf, key) == attrs.get(key, 0 if key == "rotation" else 1), name + "/" + key)
        point(name + "/extrusion", ref.dxf.extrusion, attrs.get("extrusion", (0, 0, 1)))
        lines = list(ref.virtual_entities())
        require(len(lines) == 1 and lines[0].dxftype() == "LINE", name + " virtual LINE")
        point(name + "/start", lines[0].dxf.start, expected[0])
        point(name + "/end", lines[0].dxf.end, expected[1])
    outer = by_layer["NESTED"]
    require(outer.dxf.name == "ASSEMBLY", "outer block name")
    inner = list(doc.blocks.get("ASSEMBLY").query("INSERT"))
    require(len(inner) == 1 and inner[0].dxf.name == "PART", "nested block reference")
    im, om = inner[0].matrix44(), outer.matrix44()
    line = doc.blocks.get("PART").query("LINE")[0]
    point("nested/start", om.transform(im.transform(line.dxf.start)), (32, 32, 56))
    point("nested/end", om.transform(im.transform(line.dxf.end)), (20, 29, 48))
    lines = list(msp.query("LINE"))
    require(len(lines) == 1, "standalone LINE count")
    point("line/wcs-start", lines[0].dxf.start, (4, 22, 42))
    point("line/wcs-end", lines[0].dxf.end, (7, 16, 34))
    point("line/extrusion", lines[0].dxf.extrusion, TILT)
    circles = list(msp.query("CIRCLE"))
    require(len(circles) == 3, "CIRCLE count")
    x1, x2 = 1 / 128, 1 / 64
    z1, z2 = math.sqrt(1-x1*x1), math.sqrt(1-x2*x2)
    expected_centers = ((-4, 7.6, 46.8), (2*z1+4*x1, 3, -2*x1+4*z1),
                        (-3*z2+4*x2, 2, 3*x2+4*z2))
    for i, (circle, expected) in enumerate(zip(circles, expected_centers)):
        require(circle.dxf.radius == (2 if i == 0 else 1), "circle radius")
        point(f"circle/{i}/center", circle.ocs().to_wcs(circle.dxf.center), expected)
    print(f"{path.name}: {len(errors)} vector checks, max error={max(errors.values()):.12g} mm")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--fixture-only", action="store_true")
    modes.add_argument("--binary", type=Path, help="built nodes-dxf executable from #1109")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "source.dxf"
        fixture(source)
        verify(source)
        original = pairs(source)
        canonical = root / "canonical.dxf"
        canonical.write_bytes("".join(f"{c}\n{v}\n" for c, v in original).encode("utf-8"))
        require(pairs(canonical) == original, "canonical group order/value changed")
        verify(canonical)
        if args.fixture_only:
            print(f"ezdxf {ezdxf.__version__}: {len(original)} groups; independent reference only; NODES NOT RUN")
            return
        binary = args.binary.resolve(strict=True)
        def run(command, src, dst):
            subprocess.run([str(binary), command, str(src), str(dst)], check=True, timeout=60)
        roundtrip, decoded, encoded = (root / p for p in ("roundtrip.dxf", "groups.json", "encoded.dxf"))
        run("roundtrip", source, roundtrip)
        run("decode", source, decoded)
        groups = json.loads(decoded.read_text(encoding="utf-8"))["groups"]
        require([(g["code"], g["value"]) for g in groups] == original, "decoded groups changed")
        run("encode", decoded, encoded)
        for path in (roundtrip, encoded):
            require(pairs(path) == original, path.name + " groups changed")
            verify(path)
        print(f"ezdxf {ezdxf.__version__}: NODES transport verified; NOT native CAD geometry")


if __name__ == "__main__":
    main()
