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
        name for name, node in nodes.items() if node["native_v1_addable"]
    }
    value_spec = next(p for p in nodes["number"]["inputs"] if p["id"] == "value")
    numeric = Draft202012Validator(value_spec["numeric_schema"])
    Draft202012Validator.check_schema(value_spec["numeric_schema"])
    assert numeric.is_valid(25) and not numeric.is_valid(1000001)
    assert all(nodes[name]["untrusted_graph_allowed"] for name in allowed)
    assert catalog["operation_eligibility"] == "requires_runtime_validation_and_host_authorization"
    assert catalog["limits"]["request_bytes"] == 1024 * 1024
    assert catalog["graph_modes"]["native_multi_port"]["available"] is False
    assert catalog["graph_modes"]["native_multi_port"]["dependency_issue"] == 1042
    assert catalog["cad"]["direct_object_registry"]["available"] is False
    assert catalog["cad"]["direct_object_registry"]["dependency_issue"] == 1063
    assert {command["id"] for command in catalog["cad"]["commands"] if command["available"]} == set(
        schemas["cad"]["properties"]["command"]["enum"]
    )
    assert value_spec["type"] in value_spec["accepted_source_types"]
    assert nodes["point"]["outputs"][0]["type"] not in value_spec["accepted_source_types"]
    for node in nodes.values():
        permitted = node["untrusted_graph_allowed"]
        operations = node["native_v1_operations"]
        assert operations["add"] == node["native_v1_addable"]
        assert all(operations[key] == permitted for key in ("move", "remove", "group", "ungroup"))
        assert len({p["id"] for p in node["inputs"]}) == len(node["inputs"])
        outputs = node["outputs"]
        assert len({p["id"] for p in outputs}) == len(outputs)
        assert node["output_count"] == len(outputs)
        assert node["dynamic_outputs"] is False
        assert node["output_declaration"] == "fixed_by_node_kind"
        assert outputs[0]["id"] == 0 and outputs[0]["role"] == "legacy_primary"
        assert [p["index"] for p in outputs] == list(range(len(outputs)))
        assert all(p["description"] for p in outputs)
        assert all((p["unit_status"] == "reviewed") == (p["unit"] is not None) for p in outputs)
        assert all(not p["native_v1"] and p["experimental_delivery"] == "on_demand"
                   for p in outputs[1:])
        assert node["grasshopper_outputs"]["runtime_verified"] is False
        if outputs[0]["type"] == "Point":
            assert [(p["id"], p["label"], p["type"]) for p in outputs[1:]] == [
                (1, "X", "Number"), (2, "Y", "Number"), (3, "Z", "Number")]
        elif node["kind"] == "set_dispatch":
            assert [(p["id"], p["label"], p["type"]) for p in outputs[1:]] == [
                (1, "A", "Any"), (2, "B", "Any")]
            assert all(p["experimental_requires_unbaked_source"] for p in outputs[1:])
        else:
            assert len(outputs) == 1
        for port in node["inputs"]:
            ops = port["native_v1_operations"]
            assert ops["connect"] == ops["disconnect"] == permitted
            assert ops["set"] == ops["reset"] == (permitted and port["numeric_schema"] is not None)
            assert len(set(port["accepted_source_types"])) == len(port["accepted_source_types"])
            if port["numeric_schema"] is not None:
                Draft202012Validator.check_schema(port["numeric_schema"])
    add_settings = {s["id"]: s for s in nodes["add"]["settings"]}
    for node in nodes.values():
        for setting in node["settings"]:
            schema = setting["numeric_schema"]
            Draft202012Validator.check_schema(schema)
            assert schema["enum"] == [c["value"] for c in setting["choices"]]
    assert add_settings["__data_matching"]["numeric_schema"]["enum"] == [0, 1, 2]
    assert add_settings["__tree_port:a"]["numeric_schema"]["enum"] == [0, 1, 2, 3, 4, 5]
    assert add_settings["__wire:a"]["scope"] == "presentation"
    point_x = next(p for p in nodes["point"]["outputs"] if p["label"] == "X")
    assert point_x["native_v1"] is False
    assert point_x["unit"] == "mm"
    assert nodes["construct_vector"]["outputs"][1]["unit"] is None
    assert [p["id"] for p in nodes["construct_vector"]["grasshopper_outputs"]["outputs"]] == ["V", "L"]
    assert [p["id"] for p in nodes["set_dispatch"]["grasshopper_outputs"]["outputs"]] == ["A", "B"]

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
        cmd = catalog["cad"]["commands"][0]
        assert [arg["id"] for arg in cmd["cli_arguments"]] == [
            "project", "request", "destination", "timeout_ms"
        ]
        assert all(arg["default"] is None for arg in cmd["cli_arguments"])
        request_path = write(root / "cad.json", cad)
        typed = root / "typed.stl"
        exported = cli("cad", edited, request_path, typed)
        assert exported["format"] == cmd["output"]["format"]
        assert exported["units"] == "millimeters" and cmd["output"]["unit"] == "mm"
        assert exported["printability_verified"] is cmd["constraints"]["printability_verified"]
        assert exported["triangles"] > 0 and typed.is_file()
        before = edited.read_bytes()
        for destination in (edited, request_path, root / "wrong.obj"):
            cli("cad", edited, request_path, destination, success=False)
        assert edited.read_bytes() == before
        assert json.loads(request_path.read_text(encoding="utf-8")) == cad
        assert not (root / "wrong.obj").exists()
        cli("export-stl", edited, root / "legacy.stl")
        assert (root / "typed.stl").read_bytes() == (root / "legacy.stl").read_bytes()
        cad["command"] = "unknown"
        assert not validators["cad"].is_valid(cad)
        cli("cad", edited, write(root / "bad_cad.json", cad), root / "bad.stl", success=False)
        assert not (root / "bad.stl").exists()

        # The #1063 registry is not on main: never advertise or dispatch draft
        # direct-CAD commands through the unrelated graph-based STL adapter.
        for command in ("cad.line", "cad.box", "cad.move_brep"):
            unsupported = {"capability_version": 2, "command": command}
            assert not validators["cad"].is_valid(unsupported)
            cli("cad", edited, write(root / "future_cad.json", unsupported),
                root / "bad.stl", success=False)
            assert not (root / "bad.stl").exists()

        # Exercise the rest of the v1 operations through the real CLI.
        size_id = result["node_ids"]["size"]
        followup = {
            "capability_version": 2,
            "graph": {"api_version": 1, "edits": [
                {"op": "disconnect", "to": solid, "input": "width"},
                {"op": "reset", "node": solid, "input": "width"},
                {"op": "move", "node": solid, "position": [250, 50]},
                {"op": "remove", "node": size_id},
            ]},
            "groups": [{"op": "ungroup", "nodes": [solid]}],
        }
        validators["graph"].validate(followup)
        restored = root / "restored.morph"
        cli("capability-apply", edited, write(root / "followup.json", followup), restored)
        restored_graph = json.loads(restored.read_bytes())["graph"]
        restored_solid = next(n for n in restored_graph["nodes"] if str(n["id"]) == solid)
        # Empty groups are intentionally omitted by the native .morph serializer.
        assert not restored_graph.get("groups", [])
        assert all(str(n["id"]) != size_id for n in restored_graph["nodes"])
        assert "width" not in restored_solid["inputs"]
        assert restored_solid["position"] == [250, 50]
        width = next(p for p in nodes["box"]["inputs"] if p["id"] == "width")
        assert restored_solid["params"]["width"] == width["numeric_schema"]["default"]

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
        add_id = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "add"))
        setting_request = {
            "capability_version": 2,
            "graph": {"api_version": 1, "edits": [
                {"op": "set", "node": add_id, "input": "__data_matching", "value": 1},
                {"op": "set", "node": add_id, "input": "__tree_port:a", "value": 1},
                {"op": "set", "node": add_id, "input": "__wire:a", "value": 2},
            ]},
            "groups": [],
        }
        validators["graph"].validate(setting_request)
        original_normal = normal.read_bytes()
        settings_output = root / "settings.morph"
        cli("capability-apply", normal, write(root / "settings.json", setting_request), settings_output)
        saved_add = next(n for n in json.loads(settings_output.read_bytes())["graph"]["nodes"]
                         if str(n["id"]) == add_id)
        for edit in setting_request["graph"]["edits"]:
            setting_schema = Draft202012Validator(add_settings[edit["input"]]["numeric_schema"])
            setting_schema.validate(edit["value"])
            assert saved_add["params"][edit["input"]] == edit["value"]
        setting_request["graph"]["edits"][0]["value"] = 3
        assert not Draft202012Validator(
            add_settings["__data_matching"]["numeric_schema"]
        ).is_valid(3)
        cli("capability-apply", normal, write(root / "bad_settings.json", setting_request),
            rejected, success=False)
        assert normal.read_bytes() == original_normal and not rejected.exists()
        p = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "point"))
        n = str(next(n["id"] for n in project["graph"]["nodes"] if n["kind"] == "add"))

        # A known Point cannot connect to a Number input on the native v1
        # path. Unknown native IDs and unknown group members must also fail
        # at runtime despite structurally valid JSON.
        for invalid_edit, invalid_groups in (
            ([{"op": "connect", "from": p, "to": n, "input": "a"}], []),
            ([{"op": "move", "node": "18446744073709551615", "position": [0, 0]}], []),
            ([{"op": "set", "node": n, "input": "a", "value": 2}],
             [{"op": "add", "name": "missing", "nodes": ["18446744073709551615"]}]),
        ):
            invalid = {
                "capability_version": 2,
                "graph": {"api_version": 1, "edits": invalid_edit},
                "groups": invalid_groups,
            }
            validators["graph"].validate(invalid)
            cli("capability-apply", normal, write(root / "invalid_context.json", invalid),
                rejected, success=False)
            assert not rejected.exists() and normal.read_bytes() == original_normal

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

        # #1042's ordered sequences have a different contract from the
        # existing single-endpoint CAS. Reject arrays until native integration.
        ordered = copy.deepcopy(wires)
        ordered["edits"][0]["expected"] = []
        ordered["edits"][0]["next"] = [wires["edits"][0]["next"]]
        assert not validators["ports"].is_valid(ordered)
        cli("port-edit", tagged, write(root / "ordered.json", ordered), rejected, success=False)
        assert not rejected.exists() and tagged.read_bytes() == tagged_bytes

        unknown = copy.deepcopy(wires)
        unknown["edits"][0]["next"]["port"] = 4294967295
        assert validators["ports"].is_valid(unknown)  # u32, but undeclared on Point
        cli("port-edit", tagged, write(root / "unknown_port.json", unknown), rejected, success=False)
        assert not rejected.exists() and tagged.read_bytes() == tagged_bytes

        del wires["edits"][0]["next"]
        assert not validators["ports"].is_valid(wires)
        cli("port-edit", tagged, write(root / "bad_wires.json", wires), rejected, success=False)
        assert not rejected.exists()

    print("Capability schema and CLI fixture checks passed.")


if __name__ == "__main__":
    main()
