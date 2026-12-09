"""Build-only cross-checks for the Windows ZIP release evidence."""
import json
import re

REPORT = "docs/development/dependency-manifests.json"
MAX_REPORT = 64 * 1024**2
MAX_BUILD_INFO = 64 * 1024


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON evidence key")
        result[key] = value
    return result


def reject_constant(_):
    raise ValueError("non-finite JSON evidence value")


def bounded_read(archive, name, limit):
    try:
        if archive.getinfo(name).file_size > limit:
            raise ValueError(f"oversized release evidence: {name}")
        with archive.open(name) as stream:
            result = stream.read(limit + 1)
    except KeyError as error:
        raise ValueError(f"missing release evidence: {name}") from error
    if len(result) > limit:
        raise ValueError(f"oversized release evidence: {name}")
    return result


def verify_evidence(archive, manifest, expected_lock):
    """Call only after the enclosing verifier has hashed every payload entry."""
    if not re.fullmatch(r"[0-9a-f]{64}", expected_lock):
        raise ValueError("expected lock hash must be a lowercase SHA-256")
    if manifest["files"]["Cargo.lock"]["sha256"] != expected_lock:
        raise ValueError("archived Cargo.lock differs from checkout")
    report = json.loads(bounded_read(archive, REPORT, MAX_REPORT),
                        object_pairs_hook=unique_object, parse_constant=reject_constant)
    if (not isinstance(report, dict) or type(report.get("schema_version")) is not int
            or report["schema_version"] != 1
            or report.get("generator") != "scripts/audit_dependencies.py"
            or type(report.get("metadata_format_version")) is not int
            or report["metadata_format_version"] != 1):
        raise ValueError("unexpected dependency evidence schema")
    if report.get("cargo_lock_sha256") != expected_lock:
        raise ValueError("dependency evidence does not match Cargo.lock")
    counts = report.get("counts")
    packages = report.get("packages")
    absent = report.get("lock_packages_absent_from_metadata")
    if (not isinstance(counts, dict) or not isinstance(packages, list)
            or not packages or not isinstance(absent, list)
            or type(counts.get("packages")) is not int
            or counts["packages"] != len(packages)
            or type(counts.get("lock_packages_absent_from_metadata")) is not int
            or counts["lock_packages_absent_from_metadata"] != len(absent)):
        raise ValueError("inconsistent dependency evidence counts")
    boundaries = report.get("evidence_boundaries")
    if not isinstance(boundaries, dict) or any(boundaries.get(key) is not False for key in (
            "license_declarations_are_legal_approval", "registry_archives_rehashed",
            "license_text_completeness_claimed")):
        raise ValueError("dependency evidence boundaries missing or changed")
    lines = bounded_read(archive, "BUILD-INFO.txt", MAX_BUILD_INFO).decode("utf-8-sig").splitlines()
    for key, value in (("Commit", manifest["source_sha"]), ("Target", manifest["target"])):
        fields = [line for line in lines if line.lstrip().casefold().startswith(key.casefold() + ":")]
        if fields != [f"{key}: {value}"]:
            raise ValueError(f"BUILD-INFO {key} mismatch or duplicate")
