#!/usr/bin/env python3
"""Developer-only external AI benchmark (#1041). No product implementation."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import statistics
import struct
import subprocess
import time
import uuid
import xml.etree.ElementTree as ET
import zipfile

LIMIT = 32 * 1024 * 1024
ROOT = Path(__file__).resolve().parents[1]
CASES = {
    "vase": {
        "shape": "vase", "parameter": "radius", "initial": 32, "final": 36,
        "description": "ねじれた花器: radius=32→36, height=104, thickness=2.4, "
                       "lobes=7, amplitude=0.18, segments=72, layers=40, twist=110 degrees",
        "triangles": 11808, "boundary": 0, "height": 104,
    },
    "catenoid": {
        "shape": "catenoid", "parameter": "radius", "initial": 20, "final": 24,
        "description": "カテノイド自由曲面: radius=20→24, extent=1.2, "
                       "u_segments=64, v_segments=32. 開いた面のまま保持",
        "triangles": 4096, "boundary": 128, "height": 57.6,
    },
    "ellipsoid": {
        "shape": "sphere", "parameter": "radius", "initial": 20, "final": 25,
        "description": "自由曲面の閉じた楕円体メッシュ: sphere radius=20→25, segments=64, rings=32, "
                       "scale_xyz sx=1.5, sy=0.75, sz=1.0",
        "triangles": 3968, "boundary": 0, "height": 50,
    },
    "block": {
        "shape": "box", "parameter": "width", "initial": 20, "final": 30,
        "description": "機械部品の角形ブランク: width=20→30, depth=10, height=12",
        "triangles": 12, "boundary": 0, "height": 12,
    },
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_bytes(path):
    require(path.is_file() and not path.is_symlink(), f"not a regular artifact: {path.name}")
    require(path.stat().st_size <= LIMIT, f"artifact too large: {path.name}")
    with path.open("rb") as stream:
        data = stream.read(LIMIT + 1)
    require(len(data) <= LIMIT, f"artifact too large: {path.name}")
    return data


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def read_json(path):
    return json.loads(read_bytes(path), parse_constant=fail, object_pairs_hook=unique_object)


def fail(value):
    raise ValueError(f"invalid numeric constant: {value}")


def write_json(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, ensure_ascii=False, allow_nan=False, indent=2)
        stream.write("\n")


def digest(path):
    return hashlib.sha256(read_bytes(path)).hexdigest()


def new_directory(path):
    path.mkdir(parents=True, exist_ok=False)
    return path.resolve()


def request(edits):
    return {"api_version": 1, "edits": edits}


def build_request(case):
    if case == "vase":
        edits = read_json(ROOT / "examples/interop/ai-vase.json")["edits"]
    else:
        kind, params = (
            ("catenoid", {"radius": 20, "extent": 1.2, "u_segments": 64, "v_segments": 32})
            if case == "catenoid" else
            ("sphere", {"radius": 20, "segments": 64, "rings": 32}) if case == "ellipsoid" else
            ("box", {"width": 20, "depth": 10, "height": 12})
        )
        edits = [
            {"op": "add", "alias": "shape", "kind": kind, "position": [20, 30]},
            {"op": "add", "alias": "output", "kind": "output", "position": [300, 30]},
            *({"op": "set", "node": "shape", "input": k, "value": v} for k, v in params.items()),
            {"op": "connect", "from": "shape", "to": "output", "input": "geometry"},
        ]
    if case == "ellipsoid":
        edits.pop()
        edits.extend([
            {"op": "add", "alias": "scale", "kind": "scale_xyz", "position": [170, 150]},
            *({"op": "set", "node": "scale", "input": k, "value": v}
              for k, v in {"sx": 1.5, "sy": 0.75, "sz": 1.0}.items()),
            {"op": "connect", "from": "shape", "to": "scale", "input": "geometry"},
            {"op": "connect", "from": "scale", "to": "output", "input": "geometry"},
        ])
    return request(edits + [
        {"op": "add", "alias": "diagnostic", "kind": "divide", "position": [20, 400]},
        {"op": "set", "node": "diagnostic", "input": "a", "value": 8},
        {"op": "set", "node": "diagnostic", "input": "b", "value": 1},
    ])


def prompt(case):
    return (
        "NODESのローカルMCPだけを使用して、空の許可済みプロジェクトで次を実行。"
        "シェル、ファイル直接編集、他サーバー、外部ファイルは使わない。"
        "不足ツールがあれば実行できない段階を明示して停止し、成功を捏造しない。"
        f"\n課題: {CASES[case]['description']}。寸法単位mm。"
        "\nカタログとセッションを取得し、形状ノードを作成・接続し明示Outputを用意。"
        "診断用Divide(8/1)を追加し評価。初期状態を before.morph、before.stl に保存/出力。"
        "寸法を指定値に変更。Divideの分母を0に変更し、拒否または診断エラーを確認。"
        "分母を2に直して再評価し、エラーがなくなり、形状が変更されたことを確認。"
        "after.morphを新規保存し、再読込して評価、after.stlとafter.3mfへ書き出す。"
        "GUIで選択したテストセッションとの同期を確認。既存ファイルは上書きしない。"
        "実行したツール名、エラーと復旧、保存場所、不足機能を報告。"
    )


def inspect_triangles(triangles):
    edges = Counter()
    directions = Counter()
    points = set()
    areas, volumes = [], []
    for a, b, c in triangles:
        require(all(math.isfinite(x) for p in (a, b, c) for x in p), "nonfinite vertex")
        require(len({a, b, c}) == 3, "collapsed triangle")
        ab = tuple(y - x for x, y in zip(a, b))
        ac = tuple(y - x for x, y in zip(a, c))
        cross = lambda u, v: (u[1]*v[2]-u[2]*v[1], u[2]*v[0]-u[0]*v[2], u[0]*v[1]-u[1]*v[0])
        area = math.hypot(*cross(ab, ac)) / 2
        require(math.isfinite(area) and area > 0, "invalid triangle area")
        areas.append(area)
        volumes.append(sum(x*y for x, y in zip(a, cross(b, c))) / 6)
        points.update((a, b, c))
        for u, v in ((a, b), (b, c), (c, a)):
            key = tuple(sorted((u, v)))
            edges[key] += 1
            directions[key] += 1 if u < v else -1
    require(points, "empty mesh")
    lo = [min(p[i] for p in points) for i in range(3)]
    hi = [max(p[i] for p in points) for i in range(3)]
    boundary = sum(n == 1 for n in edges.values())
    nonmanifold = sum(n > 2 for n in edges.values())
    conflicts = sum(n == 2 and directions[k] != 0 for k, n in edges.items())
    return {"triangles": len(areas), "vertices_exact_weld": len(points),
            "bounds_min": lo, "bounds_max": hi, "dimensions": [b-a for a, b in zip(lo, hi)],
            "area_mm2": math.fsum(areas),
            "signed_volume_mm3": math.fsum(volumes) if not (boundary or nonmanifold or conflicts) else None,
            "boundary_edges": boundary, "nonmanifold_edges": nonmanifold,
            "orientation_conflicts": conflicts}, points


def inspect_stl(path):
    data = read_bytes(path)
    require(len(data) >= 84, "short binary STL")
    count, = struct.unpack_from("<I", data, 80)
    require(count > 0 and len(data) == 84 + 50 * count, "invalid STL length/count")
    def triangles():
        for offset in range(84, len(data), 50):
            values = struct.unpack_from("<12fH", data, offset)
            require(all(math.isfinite(v) for v in values[:12]), "nonfinite STL field")
            yield tuple(tuple(values[i:i+3]) for i in (3, 6, 9))
    metrics, points = inspect_triangles(triangles())
    metrics["sha256"] = digest(path)
    return metrics, points


def inspect_3mf(path):
    # Independent restricted oracle, not a new product codec. Fail closed for
    # assemblies/transforms/multiple meshes; the three cases require one mesh.
    raw = read_bytes(path)
    import io
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        entries = archive.infolist()
        require(len(entries) <= 100 and sum(x.file_size for x in entries) <= LIMIT,
                "3MF decompressed size limit")
        models = [x for x in entries if x.filename.lower().endswith(".model")]
        require(len(models) == 1, "expected one 3MF model part")
        model = archive.read(models[0])
    model_text = model.decode("utf-8")
    require("<!DOCTYPE" not in model_text.upper() and "<!ENTITY" not in model_text.upper(),
            "XML declarations forbidden")
    root = ET.fromstring(model_text)
    ns = "{http://schemas.microsoft.com/3dmanufacturing/core/2015/02}"
    require(root.tag == ns + "model" and root.get("unit", "millimeter") == "millimeter",
            "expected millimeter 3MF")
    objects = root.findall(f"{ns}resources/{ns}object")
    items = root.findall(f"{ns}build/{ns}item")
    require(len(objects) == len(items) == 1 and items[0].get("objectid") == objects[0].get("id")
            and items[0].get("transform") is None, "unsupported 3MF build/transform")
    mesh = objects[0].find(ns + "mesh")
    require(mesh is not None, "missing 3MF mesh")
    vertices = [tuple(float(v.attrib[k]) for k in ("x", "y", "z"))
                for v in mesh.findall(f"{ns}vertices/{ns}vertex")]
    def triangles():
        for t in mesh.findall(f"{ns}triangles/{ns}triangle"):
            indices = [int(t.attrib[k]) for k in ("v1", "v2", "v3")]
            require(all(0 <= i < len(vertices) for i in indices), "invalid 3MF index")
            yield tuple(vertices[i] for i in indices)
    metrics, points = inspect_triangles(triangles())
    metrics["sha256"] = digest(path)
    return metrics, points


def close(a, b, tolerance=1e-4):
    return math.isclose(a, b, rel_tol=1e-6, abs_tol=tolerance)


def check_shape(case, phase, result, points):
    spec = CASES[case]
    value = spec[phase]
    require(result["triangles"] == spec["triangles"], "unexpected triangle count")
    require(result["boundary_edges"] == spec["boundary"], "unexpected boundary count")
    require(result["nonmanifold_edges"] == result["orientation_conflicts"] == 0, "bad edge topology")
    height = 2.4 * value if case == "catenoid" else 2 * value if case == "ellipsoid" else spec["height"]
    require(close(result["dimensions"][2], height), "unexpected height")
    if case == "block":
        require(all(close(a, b) for a, b in zip(result["dimensions"], [value, 10, 12])),
                "wrong box dimensions")
        require(close(abs(result["signed_volume_mm3"]), value * 120), "wrong box volume")
    if case == "catenoid":
        error = max(abs(math.hypot(x, y) - value * math.cosh(z/value)) for x, y, z in points)
        require(error <= 2e-4, "catenoid analytic radius error")
        result["max_analytic_error_mm"] = error
    if case == "ellipsoid":
        axes = (1.5*value, 0.75*value, value)
        error = max(abs(sum((p[i]/axes[i])**2 for i in range(3)) - 1) for p in points)
        require(error < 1e-5, "ellipsoid vertex error")
        result["max_analytic_implicit_error"] = error
        expected = 4 * math.pi * math.prod(axes) / 3
        volume = abs(result["signed_volume_mm3"])
        require(abs(volume/expected - 1) < 0.02, "ellipsoid volume error exceeds 2%")
    if case == "vase":
        require(abs(result["signed_volume_mm3"]) > 0, "zero vase volume")


def check_pair(case, directory, require_3mf=False):
    results = {}
    for phase, filename in (("initial", "before"), ("final", "after")):
        project = read_json(directory / (filename + ".morph"))
        nodes = project["graph"]["nodes"]
        spec = CASES[case]
        shapes = [n for n in nodes if n["kind"] == spec["shape"]]
        divisions = [n for n in nodes if n["kind"] == "divide"]
        require(len(shapes) == len(divisions) == 1, "missing/ambiguous parametric nodes")
        require(shapes[0]["params"].get(spec["parameter"]) == spec[phase], "saved dimension mismatch")
        fixed = {
            "vase": {"height": 104, "thickness": 2.4, "lobes": 7, "amplitude": 0.18,
                     "segments": 72, "layers": 40},
            "catenoid": {"extent": 1.2, "u_segments": 64, "v_segments": 32},
            "ellipsoid": {"segments": 64, "rings": 32},
            "block": {"depth": 10, "height": 12},
        }[case]
        require(all(shapes[0]["params"].get(k) == v for k, v in fixed.items()), "fixed parameter mismatch")
        require(not shapes[0].get("inputs") and not divisions[0].get("inputs"),
                "fixture requires explicit unconnected numeric inputs")
        require(divisions[0]["params"].get("a") == 8
                and divisions[0]["params"].get("b") == (1 if phase == "initial" else 2),
                "saved diagnostic parameter mismatch")
        # Require the effective output path, not merely an unused matching node.
        output = [n for n in nodes if n["kind"] == "output"]
        require(len(output) == 1, "expected one output node")
        upstream = output[0]["inputs"].get("geometry")
        if case == "vase":
            twists = [n for n in nodes if n["kind"] == "twist"]
            require(len(twists) == 1 and twists[0]["id"] == upstream
                    and twists[0]["inputs"].get("geometry") == shapes[0]["id"]
                    and twists[0]["params"].get("angle") == 110, "wrong vase twist chain")
        elif case == "ellipsoid":
            scales = [n for n in nodes if n["kind"] == "scale_xyz"]
            require(len(scales) == 1 and scales[0]["id"] == upstream
                    and scales[0]["inputs"] == {"geometry": shapes[0]["id"]}
                    and all(scales[0]["params"].get(k) == v
                            for k, v in {"sx": 1.5, "sy": 0.75, "sz": 1.0}.items()),
                    "wrong ellipsoid scale chain")
        else:
            require(upstream == shapes[0]["id"], "wrong output connection")
        require(all(not n.get("off", False) for n in nodes), "disabled fixture node")
        require(len(nodes) == (4 if case in {"vase", "ellipsoid"} else 3), "unexpected graph nodes")
        metrics, points = inspect_stl(directory / (filename + ".stl"))
        check_shape(case, phase, metrics, points)
        metrics["project_sha256"] = digest(directory / (filename + ".morph"))
        results[phase] = metrics
    require(results["initial"]["sha256"] != results["final"]["sha256"], "unchanged geometry bytes")
    require(results["final"]["dimensions"][0] > results["initial"]["dimensions"][0],
            "radius/width edit did not increase measured width")
    if require_3mf:
        metrics, points = inspect_3mf(directory / "after.3mf")
        check_shape(case, "final", metrics, points)
        final = results["final"]
        require(all(close(a, b) for a, b in zip(metrics["bounds_min"], final["bounds_min"]))
                and all(close(a, b) for a, b in zip(metrics["bounds_max"], final["bounds_max"]))
                and close(metrics["area_mm2"], final["area_mm2"], 0.01), "STL/3MF mismatch")
        results["3mf"] = metrics
    return results


def execute(command, directory, label, timeout):
    start = time.monotonic()
    out, err = directory / (label + ".stdout"), directory / (label + ".stderr")
    with out.open("xb") as stdout, err.open("xb") as stderr:
        try:
            completed = subprocess.run(command, cwd=directory, stdout=stdout, stderr=stderr,
                                       timeout=timeout, check=False)
            code = completed.returncode
        except subprocess.TimeoutExpired:
            code = None
    return {"name": label, "exit_code": code, "elapsed_s": time.monotonic() - start,
            "stdout_bytes": out.stat().st_size, "stderr_bytes": err.stat().st_size}


def cli_case(case, cli, directory, report):
    def call(label, *args, expected=0):
        event = execute([str(cli), *map(str, args)], directory, label, 60)
        report["commands"].append(event)
        response = read_json(directory / (label + ".stdout"))
        require(event["exit_code"] == expected and response.get("ok") is (expected == 0),
                f"{label}: unexpected CLI response")
        return response
    write_json(directory / "build.json", build_request(case))
    call("build", "build", "build.json", "before.morph")
    before = digest(directory / "before.morph")
    call("initial_evaluate", "evaluate", "before.morph")
    call("initial_export", "export-stl", "before.morph", "before.stl")
    project = read_json(directory / "before.morph")
    divide = next(n for n in project["graph"]["nodes"] if n["kind"] == "divide")
    shape = next(n for n in project["graph"]["nodes"] if n["kind"] == CASES[case]["shape"])
    edit = lambda node, key, value: {"op": "set", "node": str(node["id"]), "input": key, "value": value}
    write_json(directory / "bad.json", request([edit(divide, "b", 0)]))
    response = call("expected_error", "apply", "before.morph", "bad.json", "before.morph", expected=1)
    require(response["error"]["code"] == "evaluation_failed", "wrong failure reason")
    require(any(n["node_id"] == divide["id"] for n in response["error"]["nodes"]), "wrong error node")
    require(before == digest(directory / "before.morph"), "failed edit changed source")
    spec = CASES[case]
    write_json(directory / "repair.json", request([
        edit(divide, "b", 2), edit(shape, spec["parameter"], spec["final"])]))
    call("repair", "apply", "before.morph", "repair.json", "after.morph")
    call("reload", "validate", "after.morph")
    call("final_evaluate", "evaluate", "after.morph")
    call("final_export", "export-stl", "after.morph", "after.stl")
    require(before == digest(directory / "before.morph"), "source overwritten")
    report["geometry"] = check_pair(case, directory)
    report["status"] = "pass"


def parse_opencode(path):
    """Known JSONL event family only; absence/unknown schema is not zero usage."""
    calls = {}
    tokens = Counter()
    finishes = 0
    usage_complete = True
    malformed = 0
    errors = 0
    for line in read_bytes(path).splitlines():
        if not line.strip():
            continue
        try:
            event = json.loads(line)
            part = event.get("part", {})
            if event.get("type") == "tool_use":
                call_id = part.get("callID")
                state = part.get("state", {})
                require(isinstance(call_id, str) and isinstance(part.get("tool"), str), "unknown call schema")
                calls[call_id] = (part["tool"], state.get("status"), state.get("output"))
            elif event.get("type") == "step_finish":
                finishes += 1
                usage = part.get("tokens", {})
                for key in ("input", "output", "reasoning"):
                    value = usage.get(key)
                    if type(value) is int and value >= 0:
                        tokens[key] += value
                    else:
                        usage_complete = False
                for key in ("read", "write"):
                    value = usage.get("cache", {}).get(key)
                    if type(value) is int and value >= 0:
                        tokens["cache_" + key] += value
                    else:
                        usage_complete = False
            elif event.get("type") == "error":
                errors += 1
        except (ValueError, AttributeError, TypeError):
            malformed += 1
    return {"tool_calls": len(calls) if calls and not malformed else None,
            "tools": dict(Counter(v[0] for v in calls.values())),
            "tool_errors": sum(v[1] == "error" for v in calls.values()) if calls else None,
            "recorded_tool_output_utf8_bytes": sum(len(v[2].encode("utf-8")) for v in calls.values()
                                                   if isinstance(v[2], str)) if calls and all(
                                                       isinstance(v[2], str) for v in calls.values()) else None,
            "tokens_by_category": dict(tokens) if finishes and usage_complete and not malformed else None,
            "step_finish_events": finishes, "malformed_events": malformed, "client_errors": errors}


def triangle_signature(path):
    data = read_bytes(path)
    require(len(data) >= 84 and len(data) == 84 + 50*struct.unpack_from("<I", data, 80)[0],
            "invalid STL")
    result = Counter()
    for offset in range(84, len(data), 50):
        v = struct.unpack_from("<12fH", data, offset)
        a, b, c = (tuple(v[i:i+3]) for i in (3, 6, 9))
        result[min((a, b, c), (b, c, a), (c, a, b))] += 1
    return result


def verify_saved_projects(cli, directory, report):
    # The AI cannot pass by producing unrelated meshes with plausible bounds.
    for name in ("before", "after"):
        for label, command in (
            (name + "_verify", ["evaluate", name + ".morph"]),
            (name + "_reexport", ["export-stl", name + ".morph", name + "-verified.stl"]),
        ):
            event = execute([str(cli), *command], directory, label, 60)
            report["commands"].append(event)
            require(event["exit_code"] == 0 and read_json(directory / (label + ".stdout")).get("ok") is True,
                    "saved graph evaluation/export failed")
        require(triangle_signature(directory / (name + ".stl")) ==
                triangle_signature(directory / (name + "-verified.stl")), "saved graph / STL mismatch")


def capture(case, opencode, cli, model, directory, report, timeout):
    # Operator must provision a disposable, reviewed configuration in the fresh
    # run directory before execution. No configuration mutation or shell fallback.
    report["status"] = "needs_manual_review"
    report["commands"].append(execute([str(opencode), "--version"], directory, "version", 30))
    report["commands"].append(execute([str(opencode), "mcp", "list"], directory, "connection", 60))
    require(all(x["exit_code"] == 0 for x in report["commands"]), "client/connection command failed")
    report["client_version"] = read_bytes(directory / "version.stdout").decode("utf-8").strip()
    report["commands"].append(execute([str(opencode), "run", "--standalone", "--format", "json",
                                      "--model", model, prompt(case)], directory, "opencode", timeout))
    report["metrics"] = parse_opencode(directory / "opencode.stdout")
    require(report["commands"][-1]["exit_code"] == 0, "OpenCode failed or timed out")
    report["geometry"] = check_pair(case, directory, require_3mf=True)
    verify_saved_projects(cli, directory, report)
    require(report["metrics"]["tool_calls"] is not None and report["metrics"]["tokens_by_category"] is not None
            and not report["metrics"]["client_errors"], "missing or unsuccessful client telemetry")
    report["evidence_sha256"] = evidence_manifest(directory)
    # Even complete outputs cannot establish GUI/session synchronization,
    # actual MCP provenance, or absence of a shell fallback. Human audit required.


REVIEW_CHECKS = (
    "windows_packaged_exact_sha", "explicit_mcp_connection", "mcp_only_no_shell",
    "node_generation_and_initial_evaluation", "dimension_edit", "intentional_error_observed",
    "recovery_and_evaluation", "save_and_reload", "stl_and_3mf_exports",
    "gui_selected_session_sync", "client_model_version_and_usage",
)


# The manifest is local evidence, not an authenticated signature. Keep raw logs
# and the reviewed config private until independently sanitized.
EVIDENCE_FILES = (
    "opencode.json", "before.morph", "after.morph", "before.stl", "after.stl",
    "after.3mf", "before-verified.stl", "after-verified.stl",
    *(label + suffix for label in ("version", "connection", "opencode",
        "before_verify", "before_reexport", "after_verify", "after_reexport")
      for suffix in (".stdout", ".stderr")),
)


def full_hex(value, length):
    return isinstance(value, str) and len(value) == length and all(
        c in "0123456789abcdef" for c in value)


def evidence_manifest(directory):
    return {name: digest(directory / name) for name in EVIDENCE_FILES}


def same_observation(a, b):
    # Allow cross-platform floating-point rounding; never relax hashes/counts.
    if type(a) is float or type(b) is float:
        return type(a) in (int, float) and type(b) in (int, float) and math.isclose(
            a, b, rel_tol=1e-9, abs_tol=1e-8)
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same_observation(a[k], b[k]) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same_observation(x, y) for x, y in zip(a, b))
    return type(a) is type(b) and a == b


def verify_candidate(record, directory):
    require(record.get("schema_version") == 1 and record.get("mode") == "real_opencode"
            and record.get("status") == "needs_manual_review"
            and record.get("case") in CASES, "invalid real-client candidate")
    require(full_hex(record.get("source_revision"), 40)
            and all(full_hex(record.get(k), 64) for k in
                    ("client_sha256", "nodes_cli_sha256", "config_sha256")),
            "missing source or binary/config hash")
    require(isinstance(record.get("model"), str) and bool(record["model"].strip()),
            "missing model")
    observed = evidence_manifest(directory)
    require(record.get("evidence_sha256") == observed, "missing or changed evidence bytes")
    require(record["config_sha256"] == observed["opencode.json"], "config hash mismatch")
    require(record.get("client_version") ==
            read_bytes(directory / "version.stdout").decode("utf-8").strip()
            and bool(record.get("client_version")), "client version mismatch")
    labels = ("version", "connection", "opencode", "before_verify", "before_reexport",
              "after_verify", "after_reexport")
    commands = record["commands"]
    require(tuple(c["name"] for c in commands) == labels, "incomplete command history")
    for command in commands:
        label = command["name"]
        require(command["exit_code"] == 0, "unsuccessful command: " + label)
        for suffix in ("stdout", "stderr"):
            require(command[suffix + "_bytes"] == (directory / (label + "." + suffix)).stat().st_size,
                    "log size mismatch: " + label)
    metrics = parse_opencode(directory / "opencode.stdout")
    require(metrics == record.get("metrics") and metrics["tool_calls"] is not None
            and metrics["tool_calls"] > 0 and metrics["tokens_by_category"] is not None
            and not metrics["client_errors"], "client telemetry missing or inconsistent")
    geometry = check_pair(record["case"], directory, require_3mf=True)
    require(same_observation(record.get("geometry"), geometry), "geometry report mismatch")
    for name in ("before", "after"):
        for label in (name + "_verify", name + "_reexport"):
            require(read_json(directory / (label + ".stdout")).get("ok") is True,
                    "saved project command failed: " + label)
        require(triangle_signature(directory / (name + ".stl")) ==
                triangle_signature(directory / (name + "-verified.stl")), "saved graph/STL mismatch")
    # This verifies consistency, not whether a real executable made the evidence.
    # The independent operator still must authenticate binaries, MCP and GUI logs.


def reviewed_record(record, audit, report_path):
    verify_candidate(record, report_path.parent)
    require(record["mode"] == "real_opencode" and record["status"] == "needs_manual_review",
            "only complete real-client candidates can be reviewed")
    require(audit["report_sha256"] == digest(report_path), "review bound to wrong report")
    require(isinstance(audit["reviewer"], str) and audit["reviewer"].strip(), "missing reviewer")
    checks = audit["checks"]
    require(set(checks) == set(REVIEW_CHECKS), "review checklist incomplete")
    for name, check in checks.items():
        require(type(check["passed"]) is bool and isinstance(check["evidence"], str)
                and check["evidence"].strip(), f"missing review evidence: {name}")
    require(record["os"].startswith("Windows"), "parent acceptance requires Windows")
    status = "reviewed_pass" if all(c["passed"] for c in checks.values()) else "reviewed_fail"
    return dict(record, status=status, operator_review=audit)


def review(report_path, audit_path, output):
    record = reviewed_record(read_json(report_path), read_json(audit_path), report_path)
    # Operator attestations are not independently authenticated by this utility.
    write_json(output, record)
    return record["status"]


def measured_stats(values, attempts):
    # Missing measurements remain missing, including partial or failed runs.
    observed = []
    for value in values:
        if value is None:
            continue
        require(type(value) in (int, float) and math.isfinite(value), "invalid measurement")
        observed.append(value)
    return {"measured": len(observed), "missing": attempts - len(observed),
            "median": statistics.median(observed) if observed else None,
            "min": min(observed) if observed else None, "max": max(observed) if observed else None}


def measurement_summary(mode, rows):
    attempts = len(rows)
    def stats(extract):
        return measured_stats((extract(row) for row in rows), attempts)
    result = {"attempt_elapsed_s": stats(lambda r: r.get("elapsed_s"))}
    if mode == "deterministic_cli":
        result["cli_process_invocations"] = stats(
            lambda r: len(r["commands"]) if "commands" in r else None)
    else:
        def metric(row, key):
            return (row.get("metrics") or {}).get(key)
        def duration(row):
            return next((c.get("elapsed_s") for c in row.get("commands", [])
                         if c.get("name") == "opencode"), None)
        result["opencode_run_elapsed_s"] = stats(duration)
        for key in ("tool_calls", "tool_errors", "recorded_tool_output_utf8_bytes",
                    "malformed_events", "client_errors"):
            result[key] = stats(lambda r, k=key: metric(r, k))
        result["tokens_by_category"] = {
            key: stats(lambda r, k=key: (metric(r, "tokens_by_category") or {}).get(k))
            for key in ("input", "output", "reasoning", "cache_read", "cache_write")}
    # These observations are not certifications: a later check can still fail.
    result["geometry_observed"] = {
        phase: {
            key: stats(lambda r, p=phase, k=key: ((r.get("geometry") or {}).get(p) or {}).get(k))
            for key in ("triangles", "vertices_exact_weld", "area_mm2", "signed_volume_mm3",
                        "boundary_edges", "nonmanifold_edges", "orientation_conflicts",
                        "max_analytic_error_mm", "max_analytic_implicit_error")}
        for phase in (("initial", "final") if mode == "deterministic_cli" else
                      ("initial", "final", "3mf"))}
    return result


def summarize(paths):
    groups = {}
    seen = set()
    for path in paths:
        record = read_json(path)
        allowed_status = {"deterministic_cli": {"pass", "failed"},
                          "real_opencode": {"failed", "needs_manual_review", "reviewed_pass", "reviewed_fail"}}
        require(record.get("mode") in allowed_status and
                record.get("status") in allowed_status[record["mode"]],
                "unsupported evidence mode/status; synthetic logs are not trials")
        require(record["run_id"] not in seen, "duplicate run; use raw OR reviewed report")
        seen.add(record["run_id"])
        key = (record["mode"], record["case"], record["source_revision"], record.get("model"),
               record["os"], record["client_sha256"], record.get("nodes_cli_sha256"),
               record.get("client_version"), record.get("config_sha256"),
               record.get("machine"), record.get("processor"), record.get("logical_cpu_count"))
        groups.setdefault(key, []).append(record)
    return [{"mode": k[0], "case": k[1], "source_revision": k[2], "model": k[3], "os": k[4],
             "client_sha256": k[5], "nodes_cli_sha256": k[6], "client_version": k[7],
             "config_sha256": k[8], "machine": k[9], "processor": k[10],
             "logical_cpu_count": k[11], "attempts": len(rows),
             "statuses": dict(Counter(r["status"] for r in rows)),
             "verified_pass_rate": (sum(r["status"] == "pass" for r in rows) / len(rows)
                                    if k[0] == "deterministic_cli" else None),
             "operator_reviewed_passes_over_all_attempts": (sum(r["status"] == "reviewed_pass" for r in rows) / len(rows)
                                    if k[0] == "real_opencode" else None),
             "median_elapsed_s": statistics.median(r["elapsed_s"] for r in rows),
             "measurements": measurement_summary(k[0], rows)}
            for k, rows in groups.items()]


def make_plan(directory, revision, model, trials):
    require(full_hex(revision, 40) and isinstance(model, str) and bool(model.strip()),
            "plan requires full SHA and explicit model")
    require(type(trials) is int and 3 <= trials <= 20, "plan requires 3-20 trials per case")
    directory = new_directory(directory)
    write_json(directory / "plan.json", {"schema_version": 1, "source_revision": revision,
               "model": model, "trials_per_case": trials})
    return directory


def audit_suite(directory):
    plan = read_json(directory / "plan.json")
    require(plan.get("schema_version") == 1 and full_hex(plan.get("source_revision"), 40)
            and isinstance(plan.get("model"), str) and bool(plan["model"].strip())
            and type(plan.get("trials_per_case")) is int and 3 <= plan["trials_per_case"] <= 20,
            "invalid trial plan")
    trials = plan["trials_per_case"]
    seen = set()
    environment = None
    results = []
    for case in CASES:
        for index in range(1, trials + 1):
            name = f"{case}-{index:02d}"
            folder = directory / name
            raw = folder / "report.json"
            item = {"trial": name, "case": case, "status": "missing"}
            results.append(item)
            if not raw.exists():
                continue
            try:
                require(not folder.is_symlink(), "symlink trial directory")
                record = read_json(raw)
                require(record.get("schema_version") == 1 and record.get("mode") == "real_opencode"
                        and record.get("case") == case
                        and record.get("source_revision") == plan["source_revision"]
                        and record.get("model") == plan["model"]
                        and isinstance(record.get("os"), str) and record["os"].startswith("Windows"),
                        "trial does not match Windows/SHA/model/fixture plan")
                run_id = record.get("run_id")
                require(isinstance(run_id, str) and run_id and run_id not in seen, "duplicate/missing run ID")
                seen.add(run_id)
                status = record.get("status")
                require(status in ("failed", "needs_manual_review"), "expected original raw report")
                # Config may contain a different session/output directory per trial.
                # The operator checks semantic equivalence; never erase its hash.
                if status == "needs_manual_review":
                    verify_candidate(record, folder)
                    signature = tuple(record.get(k) for k in ("os", "machine", "processor",
                        "logical_cpu_count", "client_sha256", "client_version", "nodes_cli_sha256"))
                    if environment is None:
                        environment = signature
                    require(signature == environment, "inconsistent benchmark environment")
                    reviewed = folder / "reviewed.json"
                    if reviewed.exists():
                        value = read_json(reviewed)
                        expected = reviewed_record(record, value["operator_review"], raw)
                        require(value == expected, "review does not match original evidence")
                        status = expected["status"]
                else:
                    require(not (folder / "reviewed.json").exists(), "failed report has a review")
                item.update(status=status, run_id=run_id, failure=record.get("failure"),
                            config_sha256=record.get("config_sha256"))
            except (OSError, ValueError, KeyError, TypeError, IndexError, AttributeError,
                    zipfile.BadZipFile, ET.ParseError, OverflowError) as exc:
                item.update(status="invalid", failure=str(exc))
    counts = dict(Counter(item["status"] for item in results))
    by_case = {}
    for case in CASES:
        rows = [item for item in results if item["case"] == case]
        statuses = dict(Counter(row["status"] for row in rows))
        passes = statuses.get("reviewed_pass", 0)
        observed = sum(statuses.get(s, 0) for s in
                       ("failed", "needs_manual_review", "reviewed_pass", "reviewed_fail"))
        by_case[case] = {"planned": trials, "recorded": observed, "statuses": statuses,
                        "reviewed_passes_over_planned": passes / trials,
                        "reviewed_passes_over_recorded": passes / observed if observed else None}
    total = len(results)
    complete = not any(counts.get(k, 0) for k in ("missing", "invalid", "needs_manual_review"))
    return {"source_revision": plan["source_revision"], "model": plan["model"],
            "planned": total, "statuses": counts, "cases": by_case, "trials": results,
            "complete": complete, "all_reviewed_pass": counts.get("reviewed_pass", 0) == total,
            "operator_attestations_authenticated": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    for name in ("deterministic_cli", "real_opencode"):
        p = sub.add_parser(name)
        p.add_argument("--case", choices=CASES, required=True)
        p.add_argument("--client", type=Path, required=True, help="explicit executable path")
        p.add_argument("--output-dir", type=Path, required=True)
        p.add_argument("--source-revision", required=True, help="operator-supplied full NODES commit")
        if name == "real_opencode":
            p.add_argument("--model", required=True)
            p.add_argument("--nodes-cli", type=Path, required=True, help="matching NODES CLI for independent verification")
            p.add_argument("--reviewed-config", type=Path, required=True,
                           help="operator-reviewed disposable OpenCode project JSON config")
            p.add_argument("--timeout", type=int, default=600)
    p = sub.add_parser("plan")
    p.add_argument("--output-dir", type=Path, required=True)
    p.add_argument("--source-revision", required=True)
    p.add_argument("--model", required=True)
    p.add_argument("--trials", type=int, default=3)
    p = sub.add_parser("suite")
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("summary")
    p.add_argument("reports", type=Path, nargs="+")
    p = sub.add_parser("review")
    p.add_argument("--report", type=Path, required=True)
    p.add_argument("--audit", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p = sub.add_parser("prompt")
    p.add_argument("--case", choices=CASES, required=True)
    args = parser.parse_args()
    if args.mode == "plan":
        print(make_plan(args.output_dir, args.source_revision, args.model, args.trials))
        return 0
    if args.mode == "suite":
        result = audit_suite(args.directory)
        print(json.dumps(result, indent=2, ensure_ascii=False))
        return 0 if result["all_reviewed_pass"] else 1
    if args.mode == "summary":
        print(json.dumps(summarize(args.reports), indent=2, ensure_ascii=False))
        return 0
    if args.mode == "review":
        print(review(args.report, args.audit, args.output))
        return 0
    if args.mode == "prompt":
        print(prompt(args.case))
        return 0
    require(len(args.source_revision) == 40 and all(c in "0123456789abcdef" for c in args.source_revision),
            "source revision must be a full lowercase commit SHA")
    client = args.client.resolve(strict=True)
    require(client.is_file(), "client must be executable file")
    # Real executables may be larger than the bounded evidence files.
    with client.open("rb") as stream:
        client_hash = hashlib.file_digest(stream, "sha256").hexdigest()
    directory = new_directory(args.output_dir)
    report = {"schema_version": 1, "run_id": str(uuid.uuid4()), "mode": args.mode, "case": args.case,
              "source_revision": args.source_revision, "source_revision_verified": False,
              "client_sha256": client_hash, "os": platform.platform(),
              "machine": platform.machine() or None, "processor": platform.processor() or None,
              "logical_cpu_count": os.cpu_count(),
              "model": getattr(args, "model", None), "commands": [], "status": "failed"}
    start = time.monotonic()
    try:
        if args.mode == "deterministic_cli":
            cli_case(args.case, client, directory, report)
        else:
            require(1 <= args.timeout <= 3600, "invalid timeout")
            cli = args.nodes_cli.resolve(strict=True)
            require(cli.is_file(), "nodes-cli executable not found")
            with cli.open("rb") as stream:
                report["nodes_cli_sha256"] = hashlib.file_digest(stream, "sha256").hexdigest()
            config = read_json(args.reviewed_config.resolve(strict=True))
            write_json(directory / "opencode.json", config)
            report["config_sha256"] = digest(directory / "opencode.json")
            capture(args.case, client, cli, args.model, directory, report, args.timeout)
    except (OSError, ValueError, KeyError, TypeError, IndexError, StopIteration, zipfile.BadZipFile,
            ET.ParseError, OverflowError) as exc:
        report["status"] = "failed"
        report["failure"] = str(exc)
    report["elapsed_s"] = time.monotonic() - start
    write_json(directory / "report.json", report)
    print(f"{args.case}: {report['status']}; {directory / 'report.json'}")
    return 0 if report["status"] == "pass" else (2 if report["status"] == "needs_manual_review" else 1)


if __name__ == "__main__":
    raise SystemExit(main())
