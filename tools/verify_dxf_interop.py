#!/usr/bin/env python3
"""Independent DXF fixtures and semantic round-trip checks; optional dev-only ezdxf."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path

import ezdxf


def create_fixture(path: Path) -> None:
    doc = ezdxf.new("R2013", setup=True)
    doc.units = 4
    doc.layers.new("CUT", dxfattribs={"color": 3})
    block = doc.blocks.new("PART", base_point=(1, 2, 0))
    block.add_line((1, 2), (6, 2))
    nested = doc.blocks.new("ASSEMBLY")
    nested.add_blockref("PART", (2, 3))
    msp = doc.modelspace()
    msp.add_line((1.2345678901234567, -2), (3, 4), dxfattribs={"layer": "CUT"})
    msp.add_circle((1, 2), 3)
    msp.add_arc((0, 0), 2, 350, 10)
    msp.add_lwpolyline([(0, 0, 0.5), (4, 0, 0), (4, 2, 0)], format="xyb", close=True)
    msp.add_polyline2d([(0, 0), (1, 2), (3, 4)], close=False)
    msp.add_rational_spline([(0, 0), (1, 1), (2, 0)], [1, 0.7, 1], degree=2,
                            knots=[0, 0, 0, 1, 1, 1])
    msp.add_text("Japanese: \u65e5\u672c\u8a9e", height=2)
    msp.add_mtext(r"first\Psecond")
    dim = msp.add_linear_dim(base=(0, 3), p1=(0, 0), p2=(10, 0))
    dim.render()
    hatch = msp.add_hatch()
    hatch.paths.add_polyline_path([(0, 0), (8, 0), (8, 8), (0, 8)], flags=1)
    hatch.paths.add_polyline_path([(2, 2), (2, 4), (4, 4), (4, 2)], flags=0)
    msp.add_blockref("ASSEMBLY", (12, 13), dxfattribs={"rotation": 30, "xscale": -2, "yscale": 3})
    doc.saveas(path)


def pairs(path: Path) -> list[tuple[int, str]]:
    lines = path.read_bytes().decode("utf-8-sig").splitlines()
    assert len(lines) % 2 == 0
    return [(int(lines[i]), lines[i + 1]) for i in range(0, len(lines), 2)]


def verify(path: Path) -> None:
    doc = ezdxf.readfile(path)
    audit = doc.audit()
    assert not audit.errors, audit.errors
    assert not audit.fixes, audit.fixes
    assert doc.units == 4 and doc.layers.get("CUT").dxf.color == 3
    msp = doc.modelspace()
    assert {entity.dxftype() for entity in msp} == {
        "LINE", "CIRCLE", "ARC", "LWPOLYLINE", "POLYLINE", "SPLINE", "TEXT",
        "MTEXT", "DIMENSION", "HATCH", "INSERT",
    }
    assert tuple(msp.query("LINE")[0].dxf.start) == (1.2345678901234567, -2, 0)
    assert msp.query("LINE")[0].dxf.layer == "CUT"
    assert msp.query("CIRCLE")[0].dxf.radius == 3
    arc = msp.query("ARC")[0].dxf
    assert (arc.radius, arc.start_angle, arc.end_angle) == (2, 350, 10)
    pl = msp.query("LWPOLYLINE")[0]
    assert pl.closed and list(pl.get_points("xyb"))[0][2] == 0.5
    assert len(msp.query("POLYLINE")[0].vertices) == 3
    spline = msp.query("SPLINE")[0]
    assert list(spline.knots) == [0, 0, 0, 1, 1, 1]
    assert list(spline.weights) == [1, 0.7, 1] and len(spline.control_points) == 3
    assert msp.query("TEXT")[0].dxf.text == "Japanese: \u65e5\u672c\u8a9e"
    assert msp.query("MTEXT")[0].text == r"first\Psecond"
    dim = msp.query("DIMENSION")[0]
    assert abs(dim.get_measurement() - 10) < 1e-12
    assert dim.dxf.geometry in doc.blocks
    assert len(msp.query("HATCH")[0].paths) == 2
    ins = msp.query("INSERT")[0].dxf
    assert (ins.name, ins.rotation, ins.xscale, ins.yscale) == ("ASSEMBLY", 30, -2, 3)
    assert doc.blocks.get("ASSEMBLY").query("INSERT")[0].dxf.name == "PART"
    assert tuple(doc.blocks.get("PART").block.dxf.base_point) == (1, 2, 0)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--binary", type=Path, help="path to the built nodes-dxf executable")
    mode.add_argument("--fixture-only", action="store_true", help="no NODES execution")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "external.dxf"
        create_fixture(source)
        verify(source)
        original = pairs(source)
        # Independent canonical text reference, not output from the Rust implementation.
        canonical = root / "reference.dxf"
        canonical.write_bytes("".join(f"{code}\n{value}\n" for code, value in original).encode("utf-8"))
        verify(canonical)
        assert pairs(canonical) == original
        if args.fixture_only:
            print(f"ezdxf {ezdxf.__version__}: source and independent canonical reference valid; {len(original)} groups; NODES NOT RUN")
            return
        binary = args.binary.resolve(strict=True)
        def run(command: str, src: Path, dst: Path) -> None:
            subprocess.run([str(binary), command, str(src), str(dst)], check=True, timeout=60)
        roundtrip = root / "roundtrip.dxf"
        run("roundtrip", source, roundtrip)
        report = root / "groups.json"
        run("decode", source, report)
        assert [(g["code"], g["value"]) for g in json.loads(report.read_text(encoding="utf-8"))["groups"]] == original
        encoded = root / "encoded.dxf"
        run("encode", report, encoded)
        for path in (roundtrip, encoded):
            assert pairs(path) == original
            verify(path)
        # The destination already exists; a second write must fail without truncation.
        previous = encoded.read_bytes()
        result = subprocess.run([str(binary), "encode", str(report), str(encoded)], timeout=60)
        assert result.returncode != 0 and encoded.read_bytes() == previous
        print(f"ezdxf {ezdxf.__version__}: NODES roundtrip and decode/encode verified; {len(original)} groups")


if __name__ == "__main__":
    main()
