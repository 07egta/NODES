"""Optional independent IFC4 comparison; requires preinstalled IfcOpenShell and NumPy.

From repository root:
    cargo run --quiet --locked --bin nodes-ifc -- tests/fixtures/interop/semantic-box.ifc > ifc-report.json
    python tools/verify_ifc_interop.py ifc-report.json

Not a schema validator, exporter test or general BIM conformance certificate.
"""
import json
import math
import pathlib
import sys

import ifcopenshell
from ifcopenshell.util.placement import get_local_placement
from ifcopenshell.util.unit import calculate_unit_scale
import numpy as np


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: verify_ifc_interop.py REPORT.json")
    root = pathlib.Path(__file__).resolve().parents[1]
    model = ifcopenshell.open(str(root / "tests/fixtures/interop/semantic-box.ifc"))
    with open(sys.argv[1], encoding="utf-8") as report_file:
        report = json.load(report_file)
    wall, = model.by_type("IfcWall")
    expected = report["objects"][str(wall.id())]
    assert expected["global_id"] == wall.GlobalId
    assert expected["name"] == wall.Name
    assert expected["parent"] == wall.ContainedInStructure[0].RelatingStructure.id()
    scale = calculate_unit_scale(model) * 1000
    assert math.isclose(report["length_unit_mm"], scale)
    frame = get_local_placement(wall.ObjectPlacement)
    np.testing.assert_allclose(expected["frame"]["origin_mm"], frame[:3, 3] * scale)
    np.testing.assert_allclose(expected["frame"]["axes"], frame[:3, :3].T)
    representation, = wall.Representation.Representations
    solid, = representation.Items
    profile = solid.SweptArea
    width, height, depth = profile.XDim, profile.YDim, solid.Depth
    extrusion = expected["rectangular_extrusion"]
    np.testing.assert_allclose(extrusion["dimensions_mm"], np.array([width, height, depth]) * scale)
    assert solid.Position is None and profile.Position is None
    corners = [
        (frame @ np.array([x, y, z, 1.0]))[:3] * scale
        for z in [0.0, depth]
        for x, y in [
            (-width / 2, -height / 2),
            (width / 2, -height / 2),
            (width / 2, height / 2),
            (-width / 2, height / 2),
        ]
    ]
    np.testing.assert_allclose(extrusion["corners_mm"], corners)
    prop_set = model.by_id(61)
    prop, = prop_set.HasProperties
    assert prop_set.id() in expected["property_sets"]
    nominal = report["property_sets"]["61"]["properties"][str(prop.id())]["nominal"]
    assert nominal["value"][1]["value"] == prop.NominalValue.wrappedValue
    assert len(model.by_type("IfcDoor")) == report["other_entity_types"]["IFCDOOR"]
    print("IfcOpenShell independent metadata and placement comparison passed")


if __name__ == "__main__":
    main()
