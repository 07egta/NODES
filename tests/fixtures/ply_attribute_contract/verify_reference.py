"""Optional independent external check, not a NODES execution.

Install trimesh==4.11.1 and numpy in an isolated environment before running.
"""
from pathlib import Path

import numpy as np
import trimesh

ROOT = Path(__file__).resolve().parent
V = [(1.25, -2.5, .125), (4.75, -2.5, .125),
     (1.25, 2., .125), (1.25, -2.5, 3.625)]
F = [(0, 2, 1), (0, 1, 3), (0, 3, 2), (1, 2, 3)]
RGB = [(0, 17, 255), (255, 1, 128), (12, 200, 3), (5, 9, 42)]
NORMALS = [(1, 0, 0), (0, -1, 0), (0, 0, 1), (-1, 0, 0)]
FILES = sorted(ROOT.glob("*.ply"))
assert len(FILES) == 18
for path in FILES:
    model = trimesh.load(path, file_type="ply", process=False)
    assert np.array_equal(model.vertices, V), path
    if path.name.startswith(("point_", "zero_face_")):
        assert isinstance(model, trimesh.points.PointCloud), path
    else:
        assert isinstance(model, trimesh.Trimesh), path
        assert np.array_equal(model.faces, F), path
    if path.name.startswith("rgb_"):
        assert np.array_equal(model.visual.vertex_colors[:, :3], RGB), path
    if path.name.startswith("palette_"):
        assert np.array_equal(model.visual.vertex_colors[:, :3], [(230, 75, 53)] * 4), path
    if path.name.startswith("normal_"):
        assert np.array_equal(model.vertex_normals, NORMALS), path
    if path.name.startswith("extra_"):
        raw = model.metadata["_ply_raw"]["vertex"]["data"]
        for key, expected in [
            ("confidence", [.125, .25, .375, .5]),
            ("intensity", [256, 1256, 2256, 3256]),
            ("alpha", [255, 224, 193, 162]),
        ]:
            assert np.array_equal(np.asarray(raw[key]).ravel(), expected), (path, key)
    if path.name.startswith("face_extra_"):
        raw = model.metadata["_ply_raw"]["face"]["data"]
        assert np.array_equal(np.asarray(raw["material_id"]).ravel(), [4, 5, 6, 7]), path
    print(path.name, type(model).__name__, "OK")
print(f"trimesh {trimesh.__version__}: {len(FILES)} external fixtures passed")
