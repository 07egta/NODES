#!/usr/bin/env python3
"""Evidence collection/gate for #1068/#1050/#208; no product or AI runner."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import sys
import tempfile
from datetime import datetime, timezone

FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/cad-native-e2e/scenarios.json"
MAX_JSON = 8 * 1024 * 1024
MAX_ARTIFACT = 2 * 1024**3
SHA = re.compile(r"[a-f0-9]{40}")
SHA256 = re.compile(r"[a-f0-9]{64}")
MODES = ("physical_windows", "hosted_windows", "linux_desktop", "synthetic")
STATUSES = ("pass", "fail", "unverified")
GUI_PHASES = ("direct", "mixed", "legacy_ui")
# Local evidence index, not a new #1049 benchmark or upstream schema.
NATIVE_1049_GATES = (
    "independent_outputs", "ordered_fanin", "error_repair_cancel", "undo_redo_cluster",
    "native_save_reload", "real_ghx", "real_cli_mcp", "native_load_measurement",
)
# #1113 reviewed report v1; intentionally reject unknown versions until audited.
AI_REVIEW_CHECKS = (
    "windows_packaged_exact_sha", "explicit_mcp_connection", "mcp_only_no_shell",
    "node_generation_and_initial_evaluation", "dimension_edit", "intentional_error_observed",
    "recovery_and_evaluation", "save_and_reload", "stl_and_3mf_exports",
    "gui_selected_session_sync", "client_model_version_and_usage",
)
QUALITY_COMMANDS = (
    "cargo fmt --all -- --check",
    "cargo check --all-targets --locked",
    "cargo clippy --all-targets --locked -- -D warnings",
    "cargo test --all-targets --locked",
)
EXTENSIONS = {"video": {".mp4", ".mkv", ".webm", ".mov"},
              "screenshot": {".png", ".jpg", ".jpeg"},
              "project": {".morph"}, "box_step": {".step", ".stp"},
              "part_step": {".step", ".stp"}, "surface_step": {".step", ".stp"},
              "box_stl": {".stl"}, "part_stl": {".stl"}, "stl_oracle": {".json"}}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def now():
    return datetime.now(timezone.utc).isoformat()


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def unique(pairs):
    out = {}
    for key, value in pairs:
        require(key not in out, f"duplicate JSON key: {key}")
        out[key] = value
    return out


def reject_constant(value):
    raise ValueError(f"nonfinite JSON constant: {value}")


def read_json(path):
    with path.open("rb") as stream:
        data = stream.read(MAX_JSON + 1)
    require(len(data) <= MAX_JSON, f"JSON too large: {path}")
    return json.loads(data, object_pairs_hook=unique, parse_constant=reject_constant)


def write_json(path, value):
    # Atomic replacement within the evidence folder; single operator/writer only.
    fd, temporary = tempfile.mkstemp(prefix=".evidence-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(value, stream, ensure_ascii=False, indent=2, allow_nan=False)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def digest(path):
    size = path.stat().st_size
    require(path.is_file() and 0 < size <= MAX_ARTIFACT, f"empty/oversized artifact: {path}")
    h = hashlib.sha256()
    count = 0
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            count += len(block)
            require(count <= MAX_ARTIFACT, "artifact grew beyond limit")
            h.update(block)
    require(count == size == path.stat().st_size, f"artifact changed during reading: {path}")
    return {"sha256": h.hexdigest(), "bytes": size}


def safe(root, name):
    require(nonempty(name) and "\\" not in name and ":" not in name, "use relative POSIX paths")
    relative = Path(name)
    require(not relative.is_absolute() and ".." not in relative.parts and relative.parts,
            f"unsafe artifact path: {name}")
    # No symbolic links or junctions leaving the evidence directory.
    base = root.resolve(strict=True)
    path = (base / relative).resolve(strict=True)
    require(path.is_relative_to(base) and path.is_file(), f"not a contained regular file: {name}")
    return path


def artifact(root, role, name):
    path = safe(root, name)
    require(role not in EXTENSIONS or path.suffix.lower() in EXTENSIONS[role],
            f"wrong extension for {role}: {name}")
    return {"path": name, **digest(path)}


def gates():
    data = read_json(FIXTURE)
    require(data["version"] == 1, "unknown scenario version")
    rows = data["gates"]
    result = {row["id"]: row for row in rows}
    require(len(result) == len(rows), "duplicate gate IDs")
    return result


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def expected_errors(spec, obs):
    if not isinstance(obs, dict) or set(obs) != set(spec):
        return ["observations do not exactly match required keys"]
    errors = []
    for name, rule in spec.items():
        value = obs[name]
        if "equals" in rule:
            target = rule["equals"]
            good = type(value) is type(target) and value == target
        else:
            good = finite(value) and abs(value - rule["value"]) <= rule["abs_tol"]
        if not good:
            errors.append(f"{name}: observed {value!r}, expected {rule}")
    return errors


def init(root, source_sha, mode, version, machine, binary=None, build_info=None):
    require(bool(SHA.fullmatch(source_sha)), "need full lowercase 40-character source SHA")
    require(mode in MODES and nonempty(version) and nonempty(machine), "invalid run identity")
    if mode in ("physical_windows", "hosted_windows"):
        require(platform.system() == "Windows", "Windows modes must be initialized on Windows")
    if mode == "physical_windows":
        require(binary is not None and build_info is not None,
                "physical run requires packaged executable and BUILD-INFO")
    meta = None
    if binary is not None or build_info is not None:
        require(binary is not None and build_info is not None, "supply both binary and BUILD-INFO")
        require(binary.name.lower() in ("nodes3d.exe", "nodes.exe"), "select packaged NODES3D.exe")
        require(build_info.stat().st_size <= 65536, "BUILD-INFO too large")
        info = build_info.read_text(encoding="utf-8-sig")
        require(any(line.strip() == f"Commit: {source_sha}" for line in info.splitlines()),
                "BUILD-INFO does not name the tested SHA")
        meta = {"exe": digest(binary), "build_info": info, "build_info_digest": digest(build_info)}
    root.mkdir(parents=True, exist_ok=False)
    manifest = {
        "schema": 1, "fixture_sha256": digest(FIXTURE)["sha256"], "source_sha": source_sha,
        "mode": mode, "os": platform.platform(), "version": version, "machine": machine,
        "started_utc": now(), "package": meta,
        "results": {key: {"status": "unverified", "reason": "not executed"} for key in gates()},
    }
    write_json(root / "manifest.json", manifest)
    return manifest


def validate_identity(manifest):
    require(manifest["schema"] == 1 and manifest["fixture_sha256"] == digest(FIXTURE)["sha256"],
            "fixture/schema changed; create a new run")
    require(bool(SHA.fullmatch(manifest["source_sha"])), "invalid target SHA")
    require(manifest["mode"] in MODES and nonempty(manifest["os"])
            and nonempty(manifest["machine"]) and nonempty(manifest["version"]), "run identity missing")
    require(set(manifest["results"]) == set(gates()), "missing or unknown gates")
    if manifest["mode"] == "physical_windows":
        meta = manifest["package"]
        require(manifest["os"].startswith("Windows") and isinstance(meta, dict),
                "physical Windows identity missing")
        require(f"Commit: {manifest['source_sha']}" in
                [line.strip() for line in meta["build_info"].splitlines()],
                "package commit mismatch")
        for key in ("exe", "build_info_digest"):
            require(bool(SHA256.fullmatch(meta[key]["sha256"]))
                    and type(meta[key]["bytes"]) is int and meta[key]["bytes"] > 0,
                    "package hash missing")


def record(root, gate_id, status, reason, observations, names, duration=None, peak=None):
    path = root / "manifest.json"
    manifest = read_json(path)
    validate_identity(manifest)
    spec = gates()[gate_id]
    require(status in STATUSES and nonempty(reason), "record a result and evidence location/reason")
    require(manifest["results"][gate_id]["status"] == "unverified",
            "completed results are immutable; retry in a new run")
    require(set(names) <= set(spec["roles"]), "unexpected artifact role")
    row = {"status": status, "reason": reason, "observations": observations,
           "artifacts": {role: artifact(root, role, name) for role, name in names.items()},
           "recorded_utc": now(), "source_sha": manifest["source_sha"]}
    if spec["phase"] in GUI_PHASES:
        row["duration_s"] = duration
        row["process_peak_working_set_bytes"] = peak
    # Keep failed attempts; claiming pass with bad evidence is rejected by check.
    manifest["results"][gate_id] = row
    write_json(path, manifest)


def check_stl(root, row, target):
    # Reuse #1041's inspector output, never recalculate triangulation metrics here.
    files = row["artifacts"]
    result = read_json(safe(root, files["stl_oracle"]["path"]))
    require(result["source_sha"] == target, "STL oracle target SHA mismatch")
    require(bool(SHA256.fullmatch(result["oracle_script_sha256"])), "missing #1041 oracle hash")
    for name, volume_key, expected_dim in (
        ("box_stl", "stl_box_volume_mm3", [50, 30, 20]),
        ("part_stl", "stl_part_volume_mm3", [60, 40, 12]),
    ):
        metrics = result["meshes"][name]
        require(metrics["sha256"] == files[name]["sha256"], f"{name}: oracle on different file")
        require(all(metrics[k] == 0 for k in
                    ("boundary_edges", "nonmanifold_edges", "orientation_conflicts")),
                f"{name}: STL topology not closed/oriented")
        require(len(metrics["dimensions"]) == 3 and all(
            finite(v) and abs(v - e) <= 0.01 for v, e in zip(metrics["dimensions"], expected_dim)
        ), f"{name}: STL dimensions mismatch")
        volume = metrics["signed_volume_mm3"]
        require(finite(volume) and volume > 0
                and abs(volume - row["observations"][volume_key]) <= 1e-6,
                f"{name}: STL volume disagrees with observation")


def check_upstream_ai(root, row, target):
    path = safe(root, row["artifacts"]["upstream_report"]["path"])
    result = read_json(path)
    require(result["source_revision"] == target and result["mode"] == "real_opencode"
            and result["status"] == "reviewed_pass" and result["os"].startswith("Windows"),
            "#1041 report is not a same-SHA reviewed Windows real-client result")
    require(result["schema_version"] == 1, "unknown #1041 report schema")
    require(all(nonempty(result[k]) for k in ("run_id", "case", "model", "client_version")),
            "#1041 run/client/model identity missing")
    audit = result["operator_review"]
    require(nonempty(audit["reviewer"]) and bool(SHA256.fullmatch(audit["report_sha256"])),
            "#1041 reviewer or original report hash missing")
    reviewed_checks(audit["checks"], AI_REVIEW_CHECKS, "#1041")
    metrics = result["metrics"]
    require(type(metrics["tool_calls"]) is int and metrics["tool_calls"] > 0
            and metrics["client_errors"] == 0 and metrics["malformed_events"] == 0,
            "#1041 real client telemetry incomplete")
    tokens = metrics["tokens_by_category"]
    require(set(tokens) == {"input", "output", "reasoning", "cache_read", "cache_write"}
            and all(type(v) is int and v >= 0 for v in tokens.values()),
            "#1041 token categories incomplete")
    require(finite(result["elapsed_s"]) and result["elapsed_s"] > 0,
            "#1041 elapsed time missing")
    # Actual same-session linkage and provenance still require review of the
    # native CAD MCP log and video. A generic #1041 case is not sufficient.


def reviewed_checks(checks, keys, label):
    require(isinstance(checks, dict) and set(checks) == set(keys),
            f"{label} checklist incomplete")
    for key, item in checks.items():
        require(item["passed"] is True and nonempty(item["evidence"]),
                f"{label}: failed or missing evidence for {key}")


def check_session_link(root, shared, native, target):
    # Explicitly bind the existing upstream reviewed report and native CAD
    # evidence. This is a reviewer-authored index, not a new AI measurement.
    reports = shared["artifacts"]
    native_files = native["artifacts"]
    link = read_json(safe(root, reports["session_link"]["path"]))
    upstream = read_json(safe(root, reports["upstream_report"]["path"]))
    require(link["schema"] == 1 and link["source_sha"] == target,
            "same-session index target mismatch")
    require(link["upstream_run_id"] == upstream["run_id"],
            "same-session index references a different AI run")
    require(link["upstream_report_sha256"] == reports["upstream_report"]["sha256"]
            and link["native_mcp_log_sha256"] == native_files["mcp_log"]["sha256"]
            and link["native_project_sha256"] == native_files["project"]["sha256"]
            and link["native_video_sha256"] == native_files["video"]["sha256"],
            "same-session index references different evidence bytes")
    require(all(nonempty(link[k]) for k in
                ("session_ref", "document_ref", "reviewer", "evidence")),
            "same-session reviewer/identity/evidence missing")
    # A redacted stable reference is sufficient; never store access tokens.
    # Review must still establish the actual session from the logs and video.


def check_upstream_native(root, row, target):
    # #1159 has a documented native gate list but no stable machine report
    # format. Index its existing reviewed evidence, never fabricate results.
    result = read_json(safe(root, row["artifacts"]["upstream_report"]["path"]))
    require(result["schema"] == 1 and result["issue"] == 1049
            and result["source_sha"] == target and result["mode"] == "physical_windows",
            "#1049 index is not same-SHA physical Windows evidence")
    require(nonempty(result["reviewer"]) and nonempty(result["report_reference"]),
            "#1049 reviewed report reference missing")
    reviewed_checks(result["checks"], NATIVE_1049_GATES, "#1049")


def check_quality(root, row, target):
    files = row["artifacts"]
    quality = read_json(safe(root, files["quality_log"]["path"]))
    ci = read_json(safe(root, files["ci_reference"]["path"]))
    require(quality["schema"] == 1 and quality["source_sha"] == target,
            "quality command log index target SHA mismatch")
    commands = quality["commands"]
    require(set(commands) == set(QUALITY_COMMANDS), "quality command list incomplete")
    for command, item in commands.items():
        require(item["tested_sha"] == target and type(item["exit_code"]) is int
                and item["exit_code"] == 0 and nonempty(item["evidence"]),
                f"quality command not successful on target: {command}")
    require(ci["schema"] == 1 and ci["source_sha"] == target, "CI index SHA mismatch")
    jobs = ci["jobs"]
    require(set(jobs) == {"linux", "windows"}, "both Check jobs required")
    for os_name, item in jobs.items():
        require(item["workflow"] == "Check" and item["conclusion"] == "success"
                and type(item["run_id"]) is int and item["run_id"] > 0
                and item["tested_sha"] == target and nonempty(item["evidence"]),
                f"CI {os_name}: missing successful exact-checkout evidence")
    # PR-head metadata is not checkout evidence. The reviewer must inspect
    # the checkout log and artifact BUILD-INFO, including synthetic merge SHA.


def check(root, review_path=None):
    manifest_path = root / "manifest.json"
    manifest = read_json(manifest_path)
    validate_identity(manifest)
    results = {}
    for gate_id, spec in gates().items():
        row = manifest["results"][gate_id]
        status = row["status"]
        require(status in STATUSES, f"invalid status: {gate_id}")
        errors = []
        try:
            require(nonempty(row["reason"]), "missing reason/evidence location")
            if status != "unverified":
                require(row["source_sha"] == manifest["source_sha"], "mixed target SHA")
            files = row.get("artifacts", {})
            require(set(files) <= set(spec["roles"]), "unknown artifact role")
            for role, item in files.items():
                require(artifact(root, role, item["path"]) == item, f"artifact changed: {role}")
            if spec["phase"] in GUI_PHASES:
                duration = row.get("duration_s")
                peak = row.get("process_peak_working_set_bytes")
                require(duration is None or (finite(duration) and duration > 0),
                        "invalid duration")
                require(peak is None or (type(peak) is int and peak > 0),
                        "invalid process peak bytes")
                if status == "pass":
                    require(duration is not None and peak is not None,
                            "missing GUI duration or process peak bytes")
            if status == "pass":
                require(set(files) == set(spec["roles"]), "required artifact missing")
                require(len({item["sha256"] for item in files.values()}) == len(files),
                        "same bytes reused for distinct roles within a gate")
                errors.extend(expected_errors(spec["expected"], row["observations"]))
                if not errors and gate_id == "export":
                    check_stl(root, row, manifest["source_sha"])
                if not errors and gate_id == "shared_1041":
                    check_upstream_ai(root, row, manifest["source_sha"])
                if not errors and gate_id == "shared_1049":
                    check_upstream_native(root, row, manifest["source_sha"])
                if not errors and gate_id == "quality_ci":
                    check_quality(root, row, manifest["source_sha"])
        except (OSError, ValueError, KeyError, TypeError, OverflowError, AttributeError, IndexError) as exc:
            errors.append(str(exc))
        results[gate_id] = {"recorded": status, "status": "invalid" if errors else status,
                            "reason": row.get("reason"), "errors": errors,
                            "duration_s": row.get("duration_s") if not errors else None,
                            "process_peak_working_set_bytes": (
                                row.get("process_peak_working_set_bytes") if not errors else None)}
    # If the linked same-session action has no valid result, the shared AI
    # report cannot independently count as acceptance of the native CAD task.
    if results["shared_1041"]["status"] == "pass":
        try:
            require(results["ai_same_session"]["status"] == "pass",
                    "native same-session gate not passed")
            check_session_link(root, manifest["results"]["shared_1041"],
                               manifest["results"]["ai_same_session"], manifest["source_sha"])
        except (OSError, ValueError, KeyError, TypeError, OverflowError, AttributeError, IndexError) as exc:
            results["shared_1041"]["status"] = "invalid"
            results["shared_1041"]["errors"].append(str(exc))
    complete = all(row["status"] == "pass" for row in results.values())
    review_errors = []
    reviewed = False
    if review_path is not None:
        try:
            review = read_json(review_path)
            require(review["manifest_sha256"] == digest(manifest_path)["sha256"],
                    "review bound to wrong manifest")
            require(nonempty(review["reviewer"]) and nonempty(review["package_provenance"]),
                    "missing independent reviewer or package provenance")
            require(set(review["checks"]) == set(results), "review checklist incomplete")
            for key, item in review["checks"].items():
                require(item["passed"] is True and nonempty(item["evidence"]),
                        f"review failed or lacks evidence: {key}")
            reviewed = True
        except (OSError, ValueError, KeyError, TypeError, OverflowError) as exc:
            review_errors.append(str(exc))
    eligible = complete and reviewed and manifest["mode"] == "physical_windows"
    return {"source_sha": manifest["source_sha"], "mode": manifest["mode"],
            "manifest_sha256": digest(manifest_path)["sha256"], "results": results,
            "gui_metrics": gui_metrics(results),
            "review_errors": review_errors,
            "status": ("operator_reviewed_candidate" if eligible else
                       "synthetic_only" if manifest["mode"] == "synthetic" else "incomplete"),
            "parent_close_authorized": False,
            "limits": "Evidence structure and manual attestations only; no independent GUI/video "
                      "or package provenance authentication. All child issues must be checked separately."}


def gui_metrics(results):
    """Report observed GUI gate timing and peak working set; never impute missing."""
    summary = {}
    for phase in GUI_PHASES:
        rows = [results[key] for key, spec in gates().items() if spec["phase"] == phase]
        group = {}
        for field in ("duration_s", "process_peak_working_set_bytes"):
            values = [row[field] for row in rows if row[field] is not None]
            group[field] = {"measured": len(values), "missing": len(rows) - len(values),
                            "min": min(values) if values else None,
                            "max": max(values) if values else None}
        group["status_counts"] = {status: sum(row["status"] == status for row in rows)
                                  for status in (*STATUSES, "invalid")}
        summary[phase] = group
    return summary


def stl_oracle(root, box, part, out):
    # Import the existing, independently maintained #1041 oracle only after integration.
    import ai_e2e_benchmark
    manifest = read_json(root / "manifest.json")
    validate_identity(manifest)
    output = root / out
    require(out == Path(out).name and out.endswith(".json") and not output.exists(),
            "output must be a new JSON basename in the evidence root")
    result = {"source_sha": manifest["source_sha"],
              "oracle_script_sha256": digest(Path(ai_e2e_benchmark.__file__))["sha256"],
              "meshes": {}}
    for role, name in (("box_stl", box), ("part_stl", part)):
        result["meshes"][role], _ = ai_e2e_benchmark.inspect_stl(safe(root, name))
    write_json(output, result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("plan")
    p = commands.add_parser("init")
    p.add_argument("root", type=Path)
    p.add_argument("--source-sha", required=True)
    p.add_argument("--mode", choices=MODES, required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--machine", required=True)
    p.add_argument("--binary", type=Path)
    p.add_argument("--build-info", type=Path)
    p = commands.add_parser("record")
    p.add_argument("root", type=Path)
    p.add_argument("gate", choices=gates())
    p.add_argument("--status", choices=STATUSES, required=True)
    p.add_argument("--reason", required=True, help="failure/blocker or concrete video/log location")
    p.add_argument("--observations", type=Path, help="JSON with gate observation keys")
    p.add_argument("--artifact", action="append", default=[], help="role=relative/path")
    p.add_argument("--duration-s", type=float)
    p.add_argument("--peak-bytes", type=int)
    p = commands.add_parser("check")
    p.add_argument("root", type=Path)
    p.add_argument("--review", type=Path)
    p = commands.add_parser("stl-oracle")
    p.add_argument("root", type=Path)
    p.add_argument("--box", required=True)
    p.add_argument("--part", required=True)
    p.add_argument("--out", default="stl-oracle.json")
    args = parser.parse_args()
    try:
        if args.command == "plan":
            print(json.dumps(read_json(FIXTURE), ensure_ascii=False, indent=2))
        elif args.command == "init":
            init(args.root, args.source_sha, args.mode, args.version, args.machine,
                 args.binary, args.build_info)
        elif args.command == "record":
            names = {}
            for entry in args.artifact:
                role, name = entry.split("=", 1)
                require(role not in names, f"duplicate role: {role}")
                names[role] = name
            obs = read_json(args.observations) if args.observations else {}
            record(args.root, args.gate, args.status, args.reason, obs, names,
                   args.duration_s, args.peak_bytes)
        elif args.command == "check":
            report = check(args.root, args.review)
            print(json.dumps(report, ensure_ascii=False, indent=2))
            return 0 if report["status"] == "operator_reviewed_candidate" else 2
        elif args.command == "stl-oracle":
            stl_oracle(args.root, args.box, args.part, args.out)
        return 0
    except (OSError, ValueError, KeyError, TypeError, OverflowError, ImportError) as exc:
        print(f"CAD evidence error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
