"""Compare normalized GH1 captures to NODES outputs, without inferring compatibility.

Use only a real GH export for the capture manifest. A digest proves file identity,
not that a person actually ran Grasshopper. No third-party dependencies.
"""
import argparse
import hashlib
import json
import math
import re
import uuid
from pathlib import Path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def values(value):
    return isinstance(value, list) and all(
        type(x) in (int, float) and math.isfinite(x) for x in value
    )


def indexed(rows, name):
    require(isinstance(rows, list), f"{name}: expected case list")
    result = {}
    for row in rows:
        key = row["id"]
        require(isinstance(key, str) and key and key not in result,
                f"{name}: duplicate or invalid case ID {key}")
        result[key] = row
    return result


def compare(fixture, nodes_report, capture_path=None):
    matrix = read_json(fixture)
    nodes = read_json(nodes_report)
    require(matrix["schema_version"] == nodes["schema_version"] == 1,
            "unsupported matrix version")
    require(re.fullmatch(r"[0-9a-f]{40}", nodes.get("source_sha") or ""),
            "NODES_SOURCE_SHA must identify the measured revision")
    expected = indexed(matrix["cases"], "fixture")
    observed = indexed(nodes["results"], "NODES")
    require(expected.keys() == observed.keys(), "NODES case IDs differ from fixture")
    captures = {}
    provenance = None
    if capture_path is not None:
        capture = read_json(capture_path)
        require(capture.get("schema_version") == 1, "unsupported capture version")
        require(capture.get("family") == "GH1", "GH2 requires a separate matrix")
        require(capture.get("fixture_sha256") == sha256(fixture),
                "capture fixture SHA-256 does not match")
        for field in ("rhino_build", "grasshopper_build", "capture_date", "operator"):
            require(isinstance(capture.get(field), str) and capture[field].strip(),
                    f"capture metadata missing: {field}")
        provenance = {field: capture[field] for field in (
            "family", "rhino_build", "grasshopper_build", "capture_date", "operator",
            "fixture_sha256"
        )}
        captures = indexed(capture["cases"], "GH1")
        require(captures.keys() <= expected.keys(), "unknown GH1 case ID")
    rows = []
    for key, case in expected.items():
        n = observed[key]
        require(n["kind"] == case["kind"] and n["inputs"] == case["inputs"]
                and n["expected"] == case["expected"]
                and n["absolute_tolerance"] == case["tolerance"],
                f"NODES report fixture mismatch: {key}")
        tol = case["tolerance"]
        require(type(tol) in (int, float) and math.isfinite(tol) and tol >= 0,
                f"invalid tolerance: {key}")
        actual = n["observed"]
        require(actual is None or values(actual), f"invalid NODES result: {key}")
        primary = (actual is not None and len(actual) == len(case["expected"])
                   and all(abs(a-b) <= tol for a, b in zip(actual, case["expected"])))
        gh = captures.get(key)
        row = {"id": key, "kind": case["kind"], "expected": case["expected"],
               "alternate_public_expectation": case["alternate"],
               "nodes": actual, "nodes_error": n["error"], "primary_match": primary,
               "grasshopper": None, "status": "NOT_RUN", "absolute_deltas": None}
        if gh is not None:
            status = gh.get("status")
            require(status in ("CAPTURED", "NOT_COMPARABLE", "FAILED"),
                    f"invalid capture status: {key}")
            if status != "CAPTURED":
                require(isinstance(gh.get("reason"), str) and gh["reason"].strip(),
                        f"missing capture failure reason: {key}")
                row.update(status=status, reason=gh["reason"])
            else:
                uuid.UUID(gh["component_guid"])
                for field in ("output_selection", "input_access", "normalization"):
                    require(isinstance(gh.get(field), str) and gh[field].strip(),
                            f"{key}: missing {field}")
                require(values(gh["observed"]), f"invalid GH1 result: {key}")
                base = capture_path.resolve().parent
                evidence = (base / gh["evidence_file"]).resolve()
                require(evidence.is_relative_to(base) and evidence.is_file(),
                        f"{key}: evidence must be a file below the capture directory")
                require(sha256(evidence) == gh["evidence_sha256"],
                        f"{key}: evidence digest mismatch")
                row.update(grasshopper=gh["observed"], component_guid=gh["component_guid"],
                           evidence_sha256=gh["evidence_sha256"],
                           output_selection=gh["output_selection"],
                           normalization=gh["normalization"])
                if actual is None:
                    row["status"] = "NODES_FAILED"
                elif len(actual) != len(gh["observed"]):
                    row["status"] = "MISMATCH"
                    row["reason"] = "different output cardinality"
                else:
                    deltas = [abs(a-b) for a, b in zip(actual, gh["observed"])]
                    # Preserve overflowed differences without emitting invalid JSON.
                    row["absolute_deltas"] = [d if math.isfinite(d) else None for d in deltas]
                    row["status"] = "MATCH" if all(d <= tol for d in deltas) else "MISMATCH"
        rows.append(row)
    comparable = sum(row["status"] in ("MATCH", "MISMATCH") for row in rows)
    matches = sum(row["status"] == "MATCH" for row in rows)
    return {
        "scope": "normalized numeric cases only; capture provenance is operator-attested",
        "source_sha": nodes["source_sha"], "fixture_sha256": sha256(fixture),
        "cases": len(rows), "node_kinds": len({row["kind"] for row in rows}),
        "independent_expected_matches": sum(row["primary_match"] for row in rows),
        "gh_capture_provenance": provenance,
        "gh_captured": sum(row["grasshopper"] is not None for row in rows),
        "gh_comparable": comparable, "gh_matches": matches,
        "gh_agreement_rate": matches / comparable if comparable else None,
        "gh_captured_agreement_rate": (matches / sum(row["grasshopper"] is not None for row in rows)
                                       if any(row["grasshopper"] is not None for row in rows) else None),
        "status_counts": {s: sum(row["status"] == s for row in rows) for s in (
            "MATCH", "MISMATCH", "NOT_RUN", "NOT_COMPARABLE", "FAILED", "NODES_FAILED"
        )},
        "results": rows,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", type=Path, default=Path(
        "tests/fixtures/gh_reference_matrix_v1.json"))
    parser.add_argument("--nodes", type=Path, required=True)
    parser.add_argument("--capture", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    result = compare(args.fixture, args.nodes, args.capture)
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(result, output, ensure_ascii=False, indent=2, allow_nan=False)
        output.write("\n")
    if (result["independent_expected_matches"] != result["cases"]
            or result["status_counts"]["MISMATCH"]
            or result["status_counts"]["NODES_FAILED"]
            or result["status_counts"]["FAILED"]):
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
