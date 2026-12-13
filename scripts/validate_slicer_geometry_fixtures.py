"""Independent, fixture-specific STL/3MF/OBJ/PLY reader; no NODES import code."""
import collections
import hashlib
import json
import math
import pathlib
import struct
import sys
import xml.etree.ElementTree as ET
import zipfile


def need(condition, message):
    if not condition:
        raise ValueError(message)


def point(seq):
    p = tuple(map(float, seq))
    need(len(p) == 3 and all(map(math.isfinite, p)), "finite XYZ")
    return p


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return (y*w-z*v, z*u-x*w, x*v-y*u)


def dot(a, b):
    return sum(x*y for x, y in zip(a, b))


def normal_check(n, tri):
    a, b, c = tri
    v = cross(sub(b, a), sub(c, a))
    length = math.sqrt(dot(v, v))
    need(length > 0 and abs(dot(n, n)-1) < 1e-6, "unit normal")
    need(dot(n, v)/length > 1-1e-6, "normal disagrees with winding")


def binary_stl(data):
    need(len(data) >= 84, "STL header")
    count, = struct.unpack_from("<I", data, 80)
    need(len(data) == 84 + 50*count, "STL record length")
    faces = []
    for n in range(count):
        values = struct.unpack_from("<12fH", data, 84+50*n)
        need(values[-1] == 0, "unexpected STL attribute")
        tri = tuple(point(values[i:i+3]) for i in (3, 6, 9))
        normal_check(point(values[:3]), tri)
        faces.append(tri)
    return faces


def ascii_stl(data):
    lines = [line.split() for line in data.decode("ascii").splitlines()]
    need(lines[0] == ["solid", "NODES"] and lines[-1] == ["endsolid", "NODES"],
         "ASCII STL envelope")
    body = lines[1:-1]
    need(len(body) % 7 == 0, "ASCII STL facet length")
    faces = []
    for i in range(0, len(body), 7):
        f = body[i:i+7]
        need(f[0][:2] == ["facet", "normal"] and f[1] == ["outer", "loop"]
             and f[5:] == [["endloop"], ["endfacet"]]
             and all(v[0] == "vertex" for v in f[2:5]), "ASCII STL grammar")
        tri = tuple(point(v[1:]) for v in f[2:5])
        normal_check(point(f[0][2:]), tri)
        faces.append(tri)
    return faces


def indexed(vertices, indices):
    need(len(indices) == 3 and len(set(indices)) == 3
         and all(0 <= i < len(vertices) for i in indices), "triangle indices")
    return tuple(vertices[i] for i in indices)


def three_mf(path):
    ns = "{http://schemas.microsoft.com/3dmanufacturing/core/2015/02}"
    ct = "{http://schemas.openxmlformats.org/package/2006/content-types}"
    rel = "{http://schemas.openxmlformats.org/package/2006/relationships}"
    model_path = "3D/3dmodel.model"
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        need(len(names) == 3 and set(names) == {
            "[Content_Types].xml", "_rels/.rels", model_path}, "3MF package members")
        need(z.testzip() is None, "3MF CRC")
        types = ET.fromstring(z.read("[Content_Types].xml"))
        need(types.tag == ct+"Types", "content types namespace")
        need(any(e.get("Extension") == "model" and e.get("ContentType") ==
                 "application/vnd.ms-package.3dmanufacturing-3dmodel+xml"
                 for e in types.findall(ct+"Default")), "model content type")
        rels = ET.fromstring(z.read("_rels/.rels"))
        need(rels.tag == rel+"Relationships" and any(
            e.get("Target") == "/"+model_path and e.get("Type") ==
            "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"
            for e in rels.findall(rel+"Relationship")), "model relationship")
        root = ET.fromstring(z.read(model_path))
    need(root.tag == ns+"model" and root.get("unit") == "millimeter", "3MF unit")
    resources = root.find(ns+"resources")
    build = root.find(ns+"build")
    need(resources is not None and build is not None, "3MF resources/build")
    objects = {}
    for obj in resources:
        need(obj.tag == ns+"object" and obj.get("type") == "model", "plain model object")
        identifier = int(obj.attrib["id"])
        need(identifier > 0 and identifier not in objects, "unique positive object ID")
        mesh = obj.find(ns+"mesh")
        need(mesh is not None, "mesh resource")
        verts = [point([v.attrib[k] for k in ("x", "y", "z")])
                 for v in mesh.find(ns+"vertices")]
        faces = [indexed(verts, [int(t.attrib[k]) for k in ("v1", "v2", "v3")])
                 for t in mesh.find(ns+"triangles")]
        objects[identifier] = faces
    ids = []
    for item in build:
        need(item.tag == ns+"item" and item.get("transform") is None, "plain build item")
        ids.append(int(item.attrib["objectid"]))
    need(len(ids) == len(objects) and set(ids) == set(objects), "3MF build references")
    return [objects[i] for i in ids]


def obj_read(data):
    vertices, objects = [], []
    for line in data.decode("ascii").splitlines():
        fields = line.split()
        if not fields or fields[0] == "#":
            continue
        if fields[0] == "o":
            objects.append([])
        elif fields[0] == "v":
            vertices.append(point(fields[1:]))
        elif fields[0] == "f":
            need(bool(objects), "OBJ object")
            objects[-1].append(indexed(vertices, [int(i)-1 for i in fields[1:]]))
        else:
            raise ValueError("unexpected OBJ record")
    return objects


def ply_read(data):
    head, sep, body = data.partition(b"end_header\n")
    need(bool(sep), "PLY header end")
    lines = head.decode("ascii").splitlines()
    need(lines[:2] == ["ply", "format binary_little_endian 1.0"], "PLY format")
    lines = [line for line in lines if not line.startswith("comment ")]
    need(len(lines) == 8 and lines[2].startswith("element vertex ")
         and lines[3:6] == ["property double x", "property double y", "property double z"]
         and lines[6].startswith("element face ")
         and lines[7] == "property list uchar uint vertex_indices", "PLY schema")
    nv, nf = int(lines[2].split()[-1]), int(lines[6].split()[-1])
    need(nv > 0 and nf > 0 and len(body) == 24*nv+13*nf, "PLY payload length")
    vertices = [point(struct.unpack_from("<3d", body, 24*i)) for i in range(nv)]
    faces = []
    for i in range(nf):
        count, *indices = struct.unpack_from("<B3I", body, 24*nv+13*i)
        need(count == 3, "PLY triangular face")
        faces.append(indexed(vertices, indices))
    return faces


# Analytic oracle: exact integer coordinates, supporting planes and volumes,
# not a re-import or a copy of the writer's triangle index list.
PRISM = {(x, y, z) for x, y in ((2, 3), (14, 3), (2, 11)) for z in (0, 5)}
TETRA = {(24, 2, 0), (30, 2, 0), (24, 6, 0), (24, 2, 3)}
EXPECTED = [(PRISM, 8, 240.0), (TETRA, 4, 12.0)]


def planes(p, shape):
    x, y, z = p
    if shape == PRISM:
        return {i for i, v in enumerate((z, z-5, x-2, y-3,
                                         2*(x-2)+3*(y-3)-24)) if v == 0}
    return {i for i, v in enumerate((z, x-24, y-2,
                                     2*(x-24)+3*(y-2)+4*z-12)) if v == 0}


def bounds(vertices):
    return [[min(p[i] for p in vertices) for i in range(3)],
            [max(p[i] for p in vertices) for i in range(3)]]


def check_shell(faces, expected):
    shape, count, expected_volume = expected
    need(len(faces) == count, "triangle count")
    vertices = set(p for tri in faces for p in tri)
    need(vertices == shape, "vertex coordinates")
    directed = collections.Counter()
    unique = set()
    volume = 0.0
    for a, b, c in faces:
        key = frozenset((a, b, c))
        need(len(key) == 3 and key not in unique, "duplicate/degenerate triangle")
        unique.add(key)
        need(bool(planes(a, shape) & planes(b, shape) & planes(c, shape)),
             "triangle not on expected surface")
        n = cross(sub(b, a), sub(c, a))
        need(dot(n, n) > 0, "triangle area")
        volume += dot(a, cross(b, c))/6
        directed.update(((a, b), (b, c), (c, a)))
    need(all(n == 1 and directed[b, a] == 1 for (a, b), n in directed.items()),
         "closed, consistently oriented edges")
    need(abs(volume-expected_volume) < 1e-8, "positive analytic volume")
    return {"vertices": len(vertices), "triangles": len(faces),
            "edges": len(directed)//2, "bounds_mm": bounds(vertices),
            "signed_volume_mm3": volume}


def check(path, fmt, count):
    data = path.read_bytes()
    if fmt == "3mf":
        groups = three_mf(path)
    elif fmt == "obj":
        groups = obj_read(data)
    else:
        faces = {"binary.stl": binary_stl, "ascii.stl": ascii_stl,
                 "ply": ply_read}[fmt](data)
        groups = [[t for t in faces if all(p in e[0] for p in t)]
                  for e in EXPECTED[:count]]
        need(sum(map(len, groups)) == len(faces), "unclassified/cross-body triangle")
    need(len(groups) == count, "body count")
    shells = [check_shell(g, e) for g, e in zip(groups, EXPECTED)]
    vertices = set(p for g in groups for tri in g for p in tri)
    lo, hi = bounds(vertices)
    return {"file": path.name, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
            "bodies": count, "triangles": sum(s["triangles"] for s in shells),
            "bounds_mm": [lo, hi], "size_mm": list(sub(hi, lo)),
            "signed_volume_mm3": sum(s["signed_volume_mm3"] for s in shells),
            "shells": shells, "stl_normals_checked": fmt.endswith(".stl")}


def main():
    directory = pathlib.Path(sys.argv[1])
    results = [check(directory / f"{name}-{fmt}", fmt, count)
               for name, count in (("prism", 1), ("pair", 2))
               for fmt in ("binary.stl", "ascii.stl", "3mf", "obj", "ply")]
    # Negative control: a truncated generated STL must fail.
    try:
        binary_stl((directory / "prism-binary.stl").read_bytes()[:-1])
    except ValueError:
        pass
    else:
        raise ValueError("truncated STL unexpectedly passed")
    # Negative control: reverse one actual facet and require the oracle to fail.
    faces = binary_stl((directory / "prism-binary.stl").read_bytes())
    a, b, c = faces[0]
    faces[0] = (a, c, b)
    try:
        check_shell(faces, EXPECTED[0])
    except ValueError:
        pass
    else:
        raise ValueError("reversed facet unexpectedly passed")
    print(json.dumps({"fixtures": results, "negative_controls": 2,
                      "external_slicers_executed": []}, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
