#!/usr/bin/env python3
"""External Python example and real-process smoke test for NODES CLI v1."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import platform
import struct
import subprocess
import sys


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def invoke(cli, command, *args, expected_code=None):
    # Argument lists and UTF-8 bytes work with spaces and Japanese Windows paths.
    p = subprocess.run([str(cli), command, *map(str, args)], shell=False,
                       capture_output=True, timeout=30, check=False)
    response = json.loads(p.stdout.decode("utf-8"))
    require(response.get("cli_version") == 1 and response.get("api_version") == 1
            and response.get("command") == command, "unexpected CLI envelope")
    if expected_code is not None:
        require(p.returncode == 1 and response.get("ok") is False
                and response.get("error", {}).get("code") == expected_code,
                f"{command}: expected {expected_code}, got {response}")
        return response["error"]
    require(p.returncode == 0 and response.get("ok") is True,
            f"{command}: exit={p.returncode}; {response}; stderr={p.stderr!r}")
    require(isinstance(response.get("result"), dict), "missing result object")
    return response["result"]


def write_request(path, edits):
    path.write_text(json.dumps({"api_version": 1, "edits": edits},
                               ensure_ascii=False, allow_nan=False), encoding="utf-8")


def add(alias, kind, x, y=0):
    return {"op": "add", "alias": alias, "kind": kind, "position": [x, y]}


def set_value(node, key, value):
    return {"op": "set", "node": node, "input": key, "value": value}


def connect(source, target, key):
    return {"op": "connect", "from": source, "to": target, "input": key}


def near(actual, expected, label):
    require(type(actual) in (int, float) and math.isfinite(actual)
            and math.isclose(actual, expected, rel_tol=0, abs_tol=1e-5),
            f"{label}: expected {expected}, got {actual}")


def find_node(result, kind):
    evaluation = result["evaluation"]
    require(evaluation["cancelled"] is False, "evaluation cancelled")
    matches = [node for node in evaluation["nodes"] if node["kind"] == kind]
    require(len(matches) == 1, f"expected exactly one {kind} node")
    node = matches[0]
    require(node["data"]["item_count"] == 1, f"{kind}: expected one item")
    return node


def inspect_stl(path, width):
    # Independent binary STL oracle: triangle count, finite data, extent, signed volume.
    raw = path.read_bytes()
    require(len(raw) == 84 + 50 * 12, "wrong binary STL size")
    require(struct.unpack_from("<I", raw, 80)[0] == 12, "wrong STL triangle count")
    vertices, volume = [], 0.0
    for offset in range(84, len(raw), 50):
        record = struct.unpack_from("<12fH", raw, offset)
        require(all(math.isfinite(x) for x in record[:12]), "non-finite STL coordinate/normal")
        a, b, c = record[3:6], record[6:9], record[9:12]
        vertices.extend((a, b, c))
        cross = (b[1]*c[2]-b[2]*c[1], b[2]*c[0]-b[0]*c[2], b[0]*c[1]-b[1]*c[0])
        volume += sum(a[i]*cross[i] for i in range(3))/6
    bounds = [[min(v[i] for v in vertices) for i in range(3)],
              [max(v[i] for v in vertices) for i in range(3)]]
    expected = [[-width/2, -5, 0], [width/2, 5, 12]]
    for row, wanted in zip(bounds, expected):
        for actual, value in zip(row, wanted):
            near(actual, value, "STL bounds")
    near(volume, width*10*12, "STL signed volume")
    return {"bounds_mm": bounds, "signed_volume_mm3": volume, "triangles": 12,
            "sha256": sha256(path)}


def check_shape(cli, project, stl, width):
    validated = invoke(cli, "validate", project)
    require(validated["evaluation_performed"] is False, "validate is not evaluate")
    result = invoke(cli, "evaluate", project)
    require(result["project"]["node_count"] == 3, "expected three nodes")
    number = find_node(result, "number")
    near(number["data"]["preview"][0]["value"], width, "connected width")
    output = find_node(result, "output")
    mesh = output["data"]["preview"][0]
    require(mesh["kind"] == "mesh" and mesh["triangle_count"] == 12, "wrong Output mesh")
    report = invoke(cli, "export-stl", project, stl)
    require(report["output_node_ids"] == [output["node_id"]]
            and report["mesh_count"] == 1 and report["triangles"] == 12
            and report["format"] == "binary_stl" and report["units"] == "millimeters"
            and report["printability_verified"] is False, "wrong STL export report")
    return number["node_id"], inspect_stl(stl, width)


def smoke(cli, output_dir):
    catalog = invoke(cli, "catalog")["catalog"]
    require(catalog["api_version"] == 1, "unsupported catalog")
    nodes = {node["kind"]: {port["key"] for port in node["inputs"]}
             for node in catalog["nodes"]}
    for kind, keys in {"number": {"value"}, "box": {"width", "depth", "height"},
                       "output": {"geometry"}}.items():
        require(keys <= nodes.get(kind, set()), f"missing catalog ports for {kind}")
    # Create a dedicated folder; never overwrite an existing project directory.
    output_dir.mkdir(parents=False, exist_ok=False)
    request, edit = output_dir / "build.json", output_dir / "edit.json"
    before, after = output_dir / "original.morph", output_dir / "edited.morph"
    write_request(request, [add("width", "number", 0), add("box", "box", 240),
                           add("output", "output", 480), set_value("width", "value", 20),
                           set_value("box", "depth", 10), set_value("box", "height", 12),
                           connect("width", "box", "width"), connect("box", "output", "geometry")])
    invoke(cli, "build", request, before)
    node_id, first = check_shape(cli, before, output_dir / "before.stl", 20)
    original_hash = sha256(before)
    # Aliases only live inside one request; discover the persistent ID by evaluating.
    write_request(edit, [set_value(str(node_id), "value", 30)])
    invoke(cli, "apply", before, edit, after)
    edited_id, second = check_shape(cli, after, output_dir / "after.stl", 30)
    require(edited_id == node_id and sha256(before) == original_hash, "source changed")
    require(first["sha256"] != second["sha256"], "geometry did not change")
    # Deliberately fail an edit: neither the input nor existing destination may change.
    bad = output_dir / "rejected.json"
    edited_hash = sha256(after)
    write_request(bad, [set_value(str(node_id), "value", 40),
                       set_value("missing-node", "value", 1)])
    invoke(cli, "apply", before, bad, after, expected_code="apply_failed")
    require(sha256(before) == original_hash and sha256(after) == edited_hash,
            "failed transaction overwrote project")
    return {"before": first, "after": second, "rejected_edit_preserved_files": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True, help="path to nodes-cli executable")
    parser.add_argument("--output-dir", type=Path, required=True, help="new directory (parent must exist)")
    parser.add_argument("--source-revision", help="caller-supplied source label, not verified by this script")
    args = parser.parse_args()
    try:
        cli = args.cli.resolve(strict=True)
        require(cli.is_file(), "CLI must be a file")
        output = args.output_dir.resolve()
        binary_hash = sha256(cli)
        observed = smoke(cli, output)
        require(sha256(cli) == binary_hash, "CLI binary changed during execution")
        result = {"ok": True, "cli_sha256": binary_hash, "source_revision": args.source_revision,
                  "source_revision_verified_by_script": False, "platform": platform.platform(),
                  "python": platform.python_version(), "observed": observed}
        (output / "report.json").write_text(json.dumps(result, indent=2)+"\n", encoding="utf-8")
        print(json.dumps(result, indent=2))
        return 0
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, IndexError, subprocess.TimeoutExpired) as exc:
        print(f"Python CLI smoke failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
