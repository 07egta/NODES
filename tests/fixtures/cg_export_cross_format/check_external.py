"""Optional independent reader for real outputs from the ignored Rust test."""
import argparse
from pathlib import Path

import numpy as np
import trimesh


VERTICES = [
    (0, 0, 0), (2, 0, 0), (0, 3, 0), (0, 0, 5),
    (11, -2, 7), (15, -2, 7), (11, 4, 7), (11, -2, 9),
]
FACES = [
    (0, 2, 1), (0, 1, 3), (0, 3, 2), (1, 2, 3),
    (4, 6, 5), (4, 5, 7), (4, 7, 6), (5, 6, 7),
]
COLORS = [(230, 75, 53)] * 4 + [(77, 187, 213)] * 4


def oriented_key(triangle):
    a, b, c = map(tuple, triangle)
    # Ignore cyclic permutations but never reversed winding.
    return min((a, b, c), (b, c, a), (c, a, b))


def verify(directory):
    expected = sorted(oriented_key([VERTICES[i] for i in f]) for f in FACES)
    for name in ("fixture.obj", "plain.ply", "colored.ply"):
        mesh = trimesh.load(directory / name, force="mesh", process=False)
        assert len(mesh.vertices) == 8 and len(mesh.faces) == 8, name
        assert sorted(oriented_key(mesh.vertices[f]) for f in mesh.faces) == expected, name
        assert np.array_equal(mesh.bounds, [[0, -2, 0], [15, 4, 9]]), name
        assert np.isclose(mesh.volume, 13.0), name
        if name == "colored.ply":
            assert mesh.visual.kind == "vertex", name
            actual = {
                tuple(v): tuple(c[:3])
                for v, c in zip(mesh.vertices, mesh.visual.vertex_colors)
            }
            assert actual == dict(zip(VERTICES, COLORS)), name
        print(f"{name}: PASS; vertices=8 faces=8 volume=13 mm^3")
    print(f"trimesh {trimesh.__version__}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    verify(parser.parse_args().directory)
