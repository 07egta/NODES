"""Independent Draft 2020-12 validation plus actual nodes-cli round trips.

Usage: python tests/capability_schema_check.py target/debug/nodes-cli
Requires the Python jsonschema package; no Rust dependency is added.
"""
import copy
import json
import pathlib
import subprocess
import sys
import tempfile

from jsonschema import Draft202012Validator


def main():
    exe = pathlib.Path(sys.argv[1]).resolve()

    def cli(*args, success=True):
        proc = subprocess.run(
            [str(exe), *(str(a) for a in args)],
            capture_output=True,
            encoding="utf-8",
            timeout=120,
            check=False,
        )
        response = json.loads(proc.stdout)
        assert response["ok"] is success, (args, response, proc.stderr)
        assert (proc.returncode == 0) is success, (args, proc.returncode)
        return response.get("result")

    def write(path, data):
        path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
        return path

    catalog = cli("capabilities")["catalog"]
    schemas = catalog["schemas"]
    validators = {}
    for name, schema in schemas.items():
        Draft202012Validator.check_schema(schema)
        validators[name] = Draft202012Validator(schema)
    nodes = {node["kind"]: node for node in catalog["nodes"]}
    assert len(nodes) == len(catalog["nodes"])
    allowed = schemas["graph"]["properties"]["graph"]["properties"]["edits"][
        "items"
    ]["oneOf"][0]["properties"]["kind"]["enum"]
    assert set(allowed) == {
        name for name, node in nodes.items() if node["untrusted_graph_allowed"]
    }
    value_spec = next(p for p in nodes["number"]["inputs"] if p["id"] == "value")
    numeric = Draft202012Validator(value_spec["numeric_schema"])
    Draft202012Validator.check_schema(value_spec["numeric_schema"])
    assert numeric.is_valid(25) and not numeric.is_valid(1000001)
    point_x = next(p for p in nodes["point"]["outputs"] if p["label"] == "X")
    assert point_x["native_v1"] is False

    with tempfile.TemporaryDirectory(prefix="nodes-capability-") as temp:
        root = pathlib.Path(temp)
        initial = root / "input.morph"
        setup = {
            "api_version": 1,
            "edits": [
                {"op": "add", "kind": "box", "alias": "solid", "position": [0, 0]},
                {"op": "add", "kind": "output", "alias": "out", "position": [200, 0]},
                {"op": "connect", "from": "solid", "to": "out", "input": "geometry"},
            ],
        }
        cli("build", write(root / "setup.json", setup), initial)
        original = initial.read_bytes()
        project = json.loads(original)
        solid = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "box"))
        graph_request = {
            "capability_version": 2,
            "graph": {
                "api_version": 1,
                "edits": [
                    {"op": "add", "kind": "number", "alias": "size", "position": [0, 100]},
                    {"op": "set", "node": "size", "input": "value", "value": 25},
                    {"op": "connect", "from": "size", "to": solid, "input": "width"},
                ],
            },
            "groups": [{"op": "add", "name": "寸法", "nodes": ["size", solid]}],
        }
        validators["graph"].validate(graph_request)
        edited = root / "edited.morph"
        result = cli("capability-apply", initial, write(root / "edit.json", graph_request), edited)
        assert isinstance(result["node_ids"]["size"], str)
        assert initial.read_bytes() == original
        updated = json.loads(edited.read_bytes())
        assert updated["graph"]["groups"][0]["name"] == "寸法"
        assert next(n for n in updated["graph"]["nodes"] if n["kind"] == "number")["params"]["value"] == 25

        bad = copy.deepcopy(graph_request)
        bad["graph"]["edits"][2]["port"] = 1
        assert not validators["graph"].is_valid(bad)
        rejected = root / "rejected.morph"
        cli("capability-apply", initial, write(root / "bad.json", bad), rejected, success=False)
        assert not rejected.exists()
        bad = copy.deepcopy(graph_request)
        bad["graph"]["edits"][1]["value"] = 1000001
        assert validators["graph"].is_valid(bad)  # context-free envelope
        assert not numeric.is_valid(bad["graph"]["edits"][1]["value"])
        cli("capability-apply", initial, write(root / "range.json", bad), rejected, success=False)
        assert not rejected.exists() and initial.read_bytes() == original

        cad = {"capability_version": 2, "command": "export_stl"}
        validators["cad"].validate(cad)
        cli("cad", edited, write(root / "cad.json", cad), root / "typed.stl")
        cli("export-stl", edited, root / "legacy.stl")
        assert (root / "typed.stl").read_bytes() == (root / "legacy.stl").read_bytes()
        cad["command"] = "unknown"
        assert not validators["cad"].is_valid(cad)
        cli("cad", edited, write(root / "bad_cad.json", cad), root / "bad.stl", success=False)
        assert not (root / "bad.stl").exists()

        # Independent tagged fixture, with no legacy wires to lower.
        port_setup = {
            "api_version": 1,
            "edits": [
                {"op": "add", "kind": "point", "alias": "p", "position": [0, 0]},
                {"op": "add", "kind": "add", "alias": "n", "position": [200, 0]},
            ],
        }
        normal = root / "port_source.morph"
        cli("build", write(root / "ports_setup.json", port_setup), normal)
        project = json.loads(normal.read_bytes())
        p = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "point"))
        n = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "add"))
        tagged = write(root / "tagged.morph", {
            "schema_version": catalog["port_schema_version"],
            "format": "nodes-port-graph",
            "project": project,
            "wires": [],
        })
        tagged_bytes = tagged.read_bytes()
        wires = {"capability_version": 2, "edits": [{
            "to": n, "input": "a", "expected": None,
            "next": {"node": p, "port": point_x["id"]},
        }]}
        validators["ports"].validate(wires)
        destination = root / "tagged-edited.morph"
        result = cli("port-edit", tagged, write(root / "wires.json", wires), destination)
        assert result["evaluation_performed"] is False
        assert json.loads(destination.read_bytes())["wires"] == [{
            "from": {"node": int(p), "port": point_x["id"]}, "to": int(n), "input": "a",
        }]
        assert tagged.read_bytes() == tagged_bytes
        cli("port-edit", destination, root / "wires.json", rejected, success=False)
        assert not rejected.exists()
        del wires["edits"][0]["next"]
        assert not validators["ports"].is_valid(wires)
        cli("port-edit", tagged, write(root / "bad_wires.json", wires), rejected, success=False)
        assert not rejected.exists()

    print("Capability schema and CLI fixture checks passed.")


if __name__ == "__main__":
    main()
