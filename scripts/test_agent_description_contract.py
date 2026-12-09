"""Semantic companion to #1437; run against the built #1162 candidate.

    python scripts/test_agent_description_contract.py target/debug/nodes-agent

Requires the same development-only jsonschema dependency as #1437. A passing
result is evidence for the exercised workspace only, not full MCP conformance,
all native node types, a shipping main binary, or manufacturing certification.
"""
import argparse
import io
import math
import os
from pathlib import Path
import tempfile
from xml.etree import ElementTree
from zipfile import ZipFile

from test_agent_input_contract import (
    Agent, Draft202012Validator, LEGACY, MODERN, outcome, registry, require,
)

# Deliberate independent golden strings reviewed against the dispatch arms at
# c12b0870a0fc44aba4688480aaae732b97696008. Changes to advertised claims require
# explicit review, even when the input schema is unchanged.
DESCRIPTIONS = {
    "agent_catalog": "Page of permitted native node types and inputs.",
    "agent_status": "Get the explicit local workspace handle and its revision.",
    "agent_graph": "Page of nodes, parameters and connections at a revision.",
    "agent_node": "Read a native node and its parameters.",
    "agent_evaluate": "Evaluate the named workspace revision; no file is written.",
    "agent_errors": "Page of errors from the current evaluated revision.",
    "agent_geometry": "Get output types, mesh counts and sampled point/curve/mesh bounds; not geometry certification.",
    "agent_preview": "Evaluate a temporary revision-bound edit and return diff and diagnostics without saving.",
    "agent_edit": "Commit one atomic native edit batch to the in-memory graph; requires current revision.",
    "agent_export_3mf": "Return bounded 3MF bytes as hex; never writes a file.",
}


def check_registry(agent, edit, export):
    inputs = registry(agent, edit, export)
    entries = agent.request("tools/list", {})["result"]["tools"]
    outputs = {}
    for entry in entries:
        name = entry["name"]
        require(entry["description"] == DESCRIPTIONS[name], (name, entry))
        hints = entry["annotations"]
        require(hints["readOnlyHint"] is (name != "agent_edit"), (name, hints))
        require(hints["openWorldHint"] is False, (name, hints))
        schema = entry["outputSchema"]
        Draft202012Validator.check_schema(schema)
        outputs[name] = Draft202012Validator(schema)
    return inputs, outputs


def call(agent, contracts, name, args, expected="ok"):
    inputs, outputs = contracts
    if name in inputs:
        Draft202012Validator(inputs[name]).validate(args)
    response = agent.tool(name, args)
    kind, message, value = outcome(response)
    require(kind == expected, (name, expected, kind, message))
    if kind == "ok":
        outputs[name].validate(value)
        import json
        require(json.loads(response["result"]["content"][0]["text"]) == value,
                (name, "text/structured output mismatch"))
    return value


def transaction(base, edits):
    return {**base, "request": {"api_version": 1, "edits": edits}}


def catalog(agent, contracts):
    nodes = {}
    offset = 0
    total = None
    for _ in range(256):
        page = call(agent, contracts, "agent_catalog", {"offset": offset})
        require(page["api_version"] == 1, page["api_version"])
        if total is None:
            total = page["total"]
        require(total == page["total"] and len(page["nodes"]) <= 16, page)
        for item in page["nodes"]:
            kind = item["kind"]
            require(kind not in nodes, ("duplicate catalog kind", kind))
            require(isinstance(item["inputs"], list), kind)
            nodes[kind] = item
        offset += len(page["nodes"])
        if page["next_offset"] is None:
            require(offset == total, (offset, total))
            break
        require(page["nodes"] and page["next_offset"] == offset, page)
    else:
        raise AssertionError("catalog pagination exceeded fixture bound")
    require({"box", "number", "add"} <= nodes.keys(), "missing native fixture kinds")
    require(not ({"script", "exact_step_export", "exact_step_import",
                  "exact_3dm_import"} & nodes.keys()), "unsupported kind advertised")
    require("value" in {port["key"] for port in nodes["number"]["inputs"]},
            "number input not advertised")
    require("a" in {port["key"] for port in nodes["add"]["inputs"]},
            "add input not advertised")
    return total


def verify_3mf(receipt, geometry):
    raw = bytes.fromhex(receipt["data"])
    require(0 < len(raw) == receipt["byte_count"] <= 128 * 1024, "3MF length")
    require(receipt["format"] == "3mf" and receipt["encoding"] == "hex"
            and receipt["file_written"] is False, "3MF receipt")
    ns = {"m": "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"}
    with ZipFile(io.BytesIO(raw)) as archive:
        require(archive.testzip() is None, "3MF CRC")
        require({"[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"}
                <= set(archive.namelist()), "3MF package members")
        root = ElementTree.fromstring(archive.read("3D/3dmodel.model"))
    require(root.attrib["unit"] == "millimeter", root.attrib)
    meshes = root.findall(".//m:mesh", ns)
    require(len(meshes) == 1, "expected one mesh")
    vertices = meshes[0].findall("m:vertices/m:vertex", ns)
    triangles = meshes[0].findall("m:triangles/m:triangle", ns)
    require(len(vertices) == geometry["mesh_vertices"] > 0, "vertex count")
    require(len(triangles) == geometry["mesh_triangles"] > 0, "triangle count")
    points = [[float(v.attrib[axis]) for axis in "xyz"] for v in vertices]
    require(all(math.isfinite(x) for point in points for x in point), "finite vertices")
    for tri in triangles:
        ids = [int(tri.attrib[k]) for k in ("v1", "v2", "v3")]
        require(len(set(ids)) == 3 and all(0 <= i < len(points) for i in ids),
                ("triangle indices", ids))
    bounds = [[min(p[i] for p in points) for i in range(3)],
              [max(p[i] for p in points) for i in range(3)]]
    require(bounds == geometry["sampled_bounds"], (bounds, geometry["sampled_bounds"]))


def exercise(agent, contracts, edit, export):
    def invoke(name, args, expected="ok"):
        return call(agent, contracts, name, args, expected)

    initial = invoke("agent_status", {})
    require(initial["revision"] == 0 and initial["node_count"] == 0
            and initial["persistent"] is False and initial["evaluated"] is False
            and initial["edit_allowed"] is edit and initial["export_allowed"] is export,
            initial)
    base = {"project": initial["project"], "revision": 0}
    empty = invoke("agent_graph", base)
    require(empty["total"] == 0 and empty["nodes"] == [], empty)
    edits = [
        {"op": "add", "alias": "box", "kind": "box", "position": [0, 0]},
        {"op": "add", "alias": "n", "kind": "number", "position": [20, 0]},
        {"op": "set", "node": "n", "input": "value", "value": 42},
        {"op": "add", "alias": "sum", "kind": "add", "position": [200, 0]},
        {"op": "connect", "from": "n", "to": "sum", "input": "a"},
    ]
    preview = invoke("agent_preview", transaction(base, edits))
    require(preview["revision"] == 0 and preview["applied"] is False
            and preview["snapshot_unchanged"] is True
            and preview["manufacturability_verified"] is False, preview)
    require(set(preview["aliases"]) == {"box", "n", "sum"}, preview)
    require(invoke("agent_status", {}) == initial, "preview changed status")
    require(invoke("agent_graph", base) == empty, "preview changed graph")
    for name in ("agent_save", "agent_export_step", "agent_gui"):
        require(invoke(name, {}, "rpc") == -32602, name)
    if not edit:
        require(invoke("agent_edit", transaction(base, edits), "rpc") == -32602,
                "unlisted edit unexpectedly callable")
    if not export:
        require(invoke("agent_export_3mf", {**base, "node": "1"}, "rpc") == -32602,
                "unlisted export unexpectedly callable")
    require(invoke("agent_status", {}) == initial, "denied calls changed status")
    if not (edit and export):
        return
    total = catalog(agent, contracts)
    committed = invoke("agent_edit", transaction(base, edits))
    require(committed["committed"] is True and committed["revision"] == 1, committed)
    ids = committed["aliases"]
    require(len(set(ids.values())) == 3, ids)
    rev = {**base, "revision": 1}
    graph = invoke("agent_graph", rev)
    by_id = {node["id"]: node for node in graph["nodes"]}
    require(graph["total"] == 3 and set(by_id) == set(ids.values()), graph)
    for alias, node_id in ids.items():
        node = invoke("agent_node", {**rev, "node": node_id})["node"]
        require(node == by_id[node_id], alias)
    require(by_id[ids["n"]]["params"]["value"] == 42, by_id)
    require(by_id[ids["sum"]]["inputs"]["a"] == ids["n"], by_id)
    box = {**rev, "node": ids["box"]}
    number = {**rev, "node": ids["sum"]}
    for name, args in (("agent_errors", rev), ("agent_geometry", box),
                       ("agent_export_3mf", box)):
        invoke(name, args, "tool_error")
    evaluated = invoke("agent_evaluate", rev)
    require(evaluated["revision"] == 1
            and evaluated["manufacturability_verified"] is False, evaluated)
    status = invoke("agent_status", {})
    require(status["evaluated"] is True and status["revision"] == 1, status)
    errors = invoke("agent_errors", rev)
    require(errors["total"] == 0 and errors["errors"] == [], errors)
    geom = invoke("agent_geometry", box)
    require(geom["types"].get("Mesh", 0) == 1
            and geom["geometry_items_omitted_from_bounds"] == 0
            and geom["manufacturability_verified"] is False, geom)
    numeric = invoke("agent_geometry", number)
    require(numeric["types"] == {"Number": 1} and numeric["sampled_bounds"] is None
            and numeric["mesh_vertices"] == numeric["mesh_triangles"] == 0, numeric)
    invoke("agent_export_3mf", number, "tool_error")
    verify_3mf(invoke("agent_export_3mf", box), geom)
    require(invoke("agent_status", {}) == status, "inspection/export changed status")
    require(invoke("agent_graph", rev) == graph, "inspection/export changed graph")
    invoke("agent_edit", transaction(rev, [
        {"op": "set", "node": ids["n"], "input": "value", "value": 7},
    ]))
    next_rev = {**rev, "revision": 2}
    require(invoke("agent_status", {})["evaluated"] is False, "stale cache retained")
    invoke("agent_geometry", box, "tool_error")
    invoke("agent_errors", next_rev, "tool_error")
    print(f"{agent.version}: {total} catalog entries; semantic/3MF checks passed")


def run(executable):
    executable = str(Path(executable).resolve(strict=True))
    original = Path.cwd()
    for version in (MODERN, LEGACY):
        for edit, export in ((False, False), (True, False), (False, True), (True, True)):
            with tempfile.TemporaryDirectory(prefix="nodes-mcp-contract-") as work:
                try:
                    os.chdir(work)
                    with Agent(executable, version, edit, export) as agent:
                        contracts = check_registry(agent, edit, export)
                        exercise(agent, contracts, edit, export)
                    require(not list(Path(work).iterdir()), "tool wrote into workspace")
                finally:
                    os.chdir(original)
    print("Description and semantic fixture passed for both protocol revisions.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", help="built nodes-agent executable")
    run(parser.parse_args().executable)
