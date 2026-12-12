#!/usr/bin/env python3
"""Opt-in, local projection of existing NODES diagnostic artifacts, not a log exporter."""
import argparse
import json
import os
from pathlib import Path
import re
import stat

MAX_BYTES = 8 * 1024 * 1024
VERSION = r"[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}"
OS = r"windows|linux|macos|freebsd"
ARCH = r"x86_64|aarch64|x86|arm"
UNKNOWN = "unknown"


def obj(value):
    return value if isinstance(value, dict) else {}


def choice(value, allowed):
    return value if isinstance(value, str) and value in allowed else UNKNOWN


def matched(value, pattern):
    return value if isinstance(value, str) and re.fullmatch(pattern, value) else UNKNOWN


def read_text(path):
    if path is None:
        return None
    try:
        if not path.is_file():
            return None
        with path.open("rb") as source:
            if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
                return None
            data = source.read(MAX_BYTES + 1)
        return data.decode("utf-8-sig") if len(data) <= MAX_BYTES else None
    except (OSError, UnicodeError, ValueError):
        return None


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def reject_constant(_value):
    raise ValueError("non-finite JSON constant")


def read_json(path):
    data = read_text(path)
    try:
        return obj(json.loads(data, object_pairs_hook=unique_object, parse_constant=reject_constant)) if data is not None else {}
    except (ValueError, RecursionError):
        return {}


def cli_result(data, command):
    data = obj(data)
    if (type(data.get("cli_version")) is not int or data["cli_version"] != 1
            or type(data.get("api_version")) is not int or data["api_version"] != 1
            or data.get("command") != command or type(data.get("ok")) is not bool):
        return {}, None
    return obj(data.get("result" if data["ok"] else "error")), data["ok"]


def startup(log):
    lines = (log or "").splitlines()
    if not lines:
        return (UNKNOWN,) * 4
    header = re.fullmatch(rf"NODES ({VERSION}) / ({OS}) ({ARCH})", lines[0])
    if not header:
        return (UNKNOWN,) * 4
    message = lines[1] if len(lines) > 1 else ""
    category = "startup_error_unclassified" if message else UNKNOWN
    for prefix, label in (
        ("Glow startup/runtime error (software requested=", "graphics_startup_or_runtime"),
        ("Unknown GUI argument:", "invalid_gui_argument"),
        ("Startup check failed:", "startup_check_failed"),
        ("Cannot create startup report:", "startup_report_failed"),
        ("Neither requested graphics mode passed the startup probe.", "startup_modes_failed"),
        ("Startup probe exited without a rendered frame.", "no_rendered_frame"),
    ):
        if message.startswith(prefix):
            category = label
            break
    return (*header.groups(), category)


def consistent(first, second):
    if first == UNKNOWN:
        return second
    if second == UNKNOWN or first == second:
        return first
    return "conflict"


def gpu_summary(vector):
    result, ok = cli_result(vector, "vector-add")
    adapter = obj(result.get("adapter")) if ok is True else {}
    kind = choice(adapter.get("device_type"), {"other", "integrated_gpu", "discrete_gpu", "virtual_gpu", "cpu"})
    backend = choice(adapter.get("backend"), {"gl"})
    software = adapter.get("software")
    if kind == UNKNOWN or type(software) is not bool or software != (kind == "cpu"):
        kind, backend, software = UNKNOWN, UNKNOWN, None
    # Never forward a driver-provided name, model, driver string or vector values.
    name = adapter.get("name")
    vendor = UNKNOWN
    if kind != UNKNOWN and isinstance(name, str):
        for brand in ("intel", "nvidia", "amd", "apple", "mesa", "microsoft"):
            if re.match(rf"^\s*{brand}\b", name, re.IGNORECASE | re.ASCII):
                vendor = brand
                break
    return {
        "source": "vector_add_compute_adapter", "device_type": kind,
        "backend": backend, "software": software, "reported_vendor_hint": vendor,
        "execution": choice(result.get("backend"), {"cpu", "cpu_fallback", "wgpu_verified"}) if ok is True else UNKNOWN,
        "fallback": choice(result.get("fallback"), {"unavailable", "device_lost", "resource_limit", "dispatch", "readback", "invalid_output"}) if ok is True else UNKNOWN,
    }


def graph_summary(diagnose):
    result, ok = cli_result(diagnose, "diagnose")
    if ok is False:
        code = choice(result.get("code"), {"invalid_project", "invalid_graph", "evaluation_timeout", "evaluation_cancelled", "evaluation_failed", "usage"})
        return code if code != UNKNOWN else "cli_error"
    report = obj(result.get("diagnostics"))
    summary = obj(report.get("summary"))
    if (ok is not True or type(report.get("schema_version")) is not int or report["schema_version"] != 1
            or "graph_error" not in report or report["graph_error"] is not None
            or summary.get("complete") is not True or summary.get("cancelled") is not False
            or type(summary.get("failed_count")) is not int or summary["failed_count"] != 0):
        return UNKNOWN
    return "no_evaluation_error"


def project_report(log=None, profile=None, build=None, vector=None, diagnose=None, manifest=None):
    version, os_name, arch, startup_error = startup(log)
    profile = obj(profile)
    if type(profile.get("schema")) is int and profile["schema"] == 1:
        version = consistent(version, matched(profile.get("package_version"), VERSION))
        os_name = consistent(os_name, matched(profile.get("os"), OS))
        arch = consistent(arch, matched(profile.get("architecture"), ARCH))
    lines = (build or "").splitlines()
    commit = UNKNOWN
    if len(lines) >= 2 and lines[0] == "NODES development build":
        match = re.fullmatch(r"Commit: ([0-9a-f]{40})", lines[1])
        if match:
            commit = match[1]
    manifest = obj(manifest)
    if type(manifest.get("schema")) is int and manifest["schema"] == 1 and manifest.get("product") == "NODES":
        version = consistent(version, matched(manifest.get("version"), VERSION))
        commit = consistent(commit, matched(manifest.get("source_sha"), r"[0-9a-f]{40}"))
    return {
        "schema": 1, "package_version": version, "build_commit": commit,
        "os": os_name, "architecture": arch, "gpu": gpu_summary(vector),
        "errors": {"startup": startup_error, "diagnose": graph_summary(diagnose)},
    }


class SafeParser(argparse.ArgumentParser):
    def error(self, _message):
        self.exit(2, "Invalid arguments; see --help.\n")


def main():
    parser = SafeParser(description=__doc__)
    for flag in ("startup-log", "ui-profile", "build-info", "vector-json", "diagnose-json", "build-manifest"):
        parser.add_argument("--" + flag, type=Path)
    args = parser.parse_args()
    report = project_report(read_text(args.startup_log), read_json(args.ui_profile),
                            read_text(args.build_info), read_json(args.vector_json),
                            read_json(args.diagnose_json), read_json(args.build_manifest))
    print(json.dumps(report, indent=2, ensure_ascii=True))


if __name__ == "__main__":
    main()
