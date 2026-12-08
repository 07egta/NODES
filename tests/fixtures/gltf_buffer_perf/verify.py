"""Independent stdlib-only verifier for gltf_buffer_perf's exact large fixture.

Usage: python3 tests/fixtures/gltf_buffer_perf/verify.py BASELINE_DIR CANDIDATE_DIR
Neither NODES nor its decoder is used. This checks the benchmark's supported
subset, not all glTF 2.0 schemas/extensions. Run Khronos Validator additionally.
"""
import base64
import hashlib
import json
import struct
import sys
from pathlib import Path

MESHES = ((125000, 150000), (60001, 125001), (60001, 125001))
PREFIX = "data:application/octet-stream;base64,"


def aligned(n):
    return (n + 3) & ~3


def read(path):
    raw = path.read_bytes()
    if path.suffix == ".gltf":
        doc = json.loads(raw)
        buffers = []
        for descriptor in doc["buffers"]:
            uri = descriptor["uri"]
            assert uri.startswith(PREFIX)
            buffers.append(base64.b64decode(uri[len(PREFIX):], validate=True))
    else:
        magic, version, total = struct.unpack_from("<4sII", raw)
        assert (magic, version, total) == (b"glTF", 2, len(raw))
        json_len, kind = struct.unpack_from("<II", raw, 12)
        assert kind == 0x4E4F534A and json_len % 4 == 0
        cursor = 20 + json_len
        doc = json.loads(raw[20:cursor])
        bin_len, kind = struct.unpack_from("<II", raw, cursor)
        assert kind == 0x004E4942 and bin_len % 4 == 0
        assert cursor + 8 + bin_len == len(raw)
        logical = doc["buffers"][0]["byteLength"]
        assert bin_len == aligned(logical)
        assert raw[cursor + 8 + logical:] == bytes(bin_len - logical)
        assert "uri" not in doc["buffers"][0]
        buffers = [raw[cursor + 8:cursor + 8 + logical]]
    assert doc["asset"]["version"] == "2.0"
    assert len(buffers) == len(doc["buffers"])
    assert all(len(b) == d["byteLength"] for b, d in zip(buffers, doc["buffers"]))
    return raw, doc, buffers


def expected_payloads():
    for vertices, triangles in MESHES:
        position = bytearray(12 * vertices)
        for i in range(vertices):
            struct.pack_into("<fff", position, 12 * i, float(i),
                             float((i // 13) % 11), -float(i % 13))
        narrow = vertices <= 65535
        stride = 6 if narrow else 12
        indices = bytearray(stride * triangles)
        for i in range(triangles):
            j = i % (vertices - 2)
            struct.pack_into("<HHH" if narrow else "<III", indices,
                             stride * i, j, j + 1, j + 2)
        yield position, indices, 5123 if narrow else 5125


def verify(path, expected):
    raw, doc, buffers = read(path)
    views = doc["bufferViews"]
    accessors = doc["accessors"]
    assert len(views) == len(accessors) == 2 * len(MESHES)
    split = path.stem == "segmented" and path.suffix == ".gltf"
    assert len(buffers) == (len(views) if split else 1)
    combined = bytearray()
    for body, ((vertices, triangles), (pos, idx, component)) in enumerate(zip(MESHES, expected)):
        primitive = doc["meshes"][body]["primitives"][0]
        assert primitive["attributes"]["POSITION"] == body * 2
        assert primitive["indices"] == body * 2 + 1
        for j, (payload, ctype, count, shape, target) in enumerate((
            (pos, 5126, vertices, "VEC3", 34962),
            (idx, component, triangles * 3, "SCALAR", 34963),
        )):
            k = body * 2 + j
            accessor, view = accessors[k], views[k]
            assert accessor["bufferView"] == k
            assert accessor["componentType"] == ctype
            assert accessor["count"] == count and accessor["type"] == shape
            assert accessor.get("byteOffset", 0) == 0
            assert view["target"] == target and view["byteLength"] == len(payload)
            start = view.get("byteOffset", 0)
            assert start % 4 == 0
            if split:
                assert view["buffer"] == k and start == 0
                assert buffers[k] == payload
            else:
                combined.extend(bytes(aligned(len(combined)) - len(combined)))
                assert view["buffer"] == 0 and start == len(combined)
                combined.extend(payload)
                assert buffers[0][start:start + len(payload)] == payload
        assert accessors[body * 2]["min"] == [0, 0, -12]
        assert accessors[body * 2]["max"] == [vertices - 1, 10, 0]
    if not split:
        # Native Document counts its final pad; segmented GLB only counts the
        # actual data before the GLB chunk's final alignment padding.
        if path.stem == "native":
            combined.extend(bytes(aligned(len(combined)) - len(combined)))
        assert buffers[0] == combined
    return raw


def main():
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    baseline, candidate = map(Path, sys.argv[1:])
    expected = list(expected_payloads())
    for name in ("native.gltf", "native.glb", "segmented.gltf", "segmented.glb"):
        before = verify(baseline / name, expected)
        after = verify(candidate / name, expected)
        assert before == after, f"byte mismatch: {name}"
        print(f"{name}: {len(after)} bytes, sha256={hashlib.sha256(after).hexdigest()}")


if __name__ == "__main__":
    main()
