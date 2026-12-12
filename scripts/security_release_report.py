#!/usr/bin/env python3
"""Build-only target dependency evidence and read-only upstream comparison.

No product dependency, downloads, automatic update, or license selection.
Python 3.11+; uses the existing audit_dependencies ledger verifier.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tempfile
import unittest

import audit_dependencies as audit

TARGETS = ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu")
SHA = re.compile(r"[0-9a-f]{40}\Z")


def git(repo, *args):
    result = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, timeout=30, check=True
    )
    audit.require(len(result.stdout) <= audit.MAX_INPUT, "Git evidence too large")
    return result.stdout


def read_json(path):
    audit.require(path.is_file() and not path.is_symlink(), "invalid metadata input")
    with path.open("rb") as handle:
        return audit.parse_json(handle.read(audit.MAX_INPUT + 1))


def identity(p):
    return (p["name"], p["version"], p.get("source"))


def row_identity(p):
    return (p["name"], p["version"], json.dumps(p["source"], sort_keys=True))


def select_graph(full, filtered):
    """Traverse the filtered graph, not the unfiltered packages array."""
    audit.require(filtered.get("version") == 1, "wrong metadata format")
    packages = {p["id"]: p for p in full["packages"]}
    selected = {p["id"]: p for p in filtered["packages"]}
    audit.require(len(selected) == len(filtered["packages"]), "duplicate package id")
    audit.require(set(selected) <= set(packages), "filtered package unknown")
    for key, p in selected.items():
        audit.require(identity(p) == identity(packages[key]), "metadata identity changed")
    nodes = filtered["resolve"]["nodes"]
    graph = {}
    features = {}
    for n in nodes:
        key = n["id"]
        audit.require(key in selected and key not in graph, "invalid resolution node")
        deps = set()
        for dep in n["deps"]:
            kinds = dep["dep_kinds"]
            audit.require(bool(kinds), "missing dependency kinds")
            audit.require(all(k["kind"] in (None, "normal", "build", "dev") for k in kinds),
                          "unknown dependency kind")
            if any(k["kind"] != "dev" for k in kinds):
                deps.add(dep["pkg"])
        graph[key] = deps
        features[key] = sorted(set(n["features"]))
    roots = [key for key in full["workspace_members"] if packages[key]["name"] == "nodes"]
    audit.require(len(roots) == 1 and roots[0] in graph, "NODES root not uniquely resolved")
    reachable = set()
    pending = list(roots)
    while pending:
        key = pending.pop()
        if key in reachable:
            continue
        audit.require(key in graph, "dangling active dependency")
        reachable.add(key)
        pending.extend(graph[key] - reachable)
    return roots[0], {k: graph[k] for k in reachable}, features


def render(full, filtered, inventory, source, target):
    audit.require(SHA.fullmatch(source) is not None and target in TARGETS, "invalid provenance")
    root, graph, features = select_graph(full, filtered)
    packages = {p["id"]: p for p in full["packages"]}
    rows = {row_identity(p): p for p in inventory["packages"]}
    refs = {}
    records = {}
    for key in graph:
        p = packages[key]
        source_info = audit.source_evidence(p.get("source"))
        row = rows[(p["name"], p["version"], json.dumps(source_info, sort_keys=True))]
        ref = "nodes:" + hashlib.sha256(json.dumps(row_identity(row)).encode()).hexdigest()
        audit.require(ref not in refs.values(), "ambiguous component identity")
        refs[key] = ref
        records[key] = {**row, "resolved_features": features[key]}
    components = []
    notices = []
    for key in sorted(graph, key=lambda k: refs[k]):
        row = records[key]
        component = {
            "type": "application" if key == root else "library",
            "bom-ref": refs[key], "name": row["name"], "version": row["version"],
            "properties": [
                {"name": "nodes:source-kind", "value": row["source"]["kind"]},
                {"name": "nodes:declared-license", "value": row["license"]["expression"] or "UNKNOWN"},
                {"name": "nodes:features", "value": json.dumps(row["resolved_features"])},
            ],
        }
        if row["source"].get("value") in (
            "registry+https://github.com/rust-lang/crates.io-index",
            "sparse+https://index.crates.io/",
        ):
            component["purl"] = "pkg:cargo/" + row["name"] + "@" + row["version"]
        # Cargo.lock checksum is the crate archive, not the installed binary.
        if row["checksum"]:
            component["properties"].append(
                {"name": "nodes:declared-registry-archive-sha256", "value": row["checksum"]}
            )
        components.append(component)
        notices.append({"bom_ref": refs[key], **row})
    notices.sort(key=lambda row: (row["name"], row["version"], row["bom_ref"]))
    sbom = {
        "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
        "metadata": {"properties": [
            {"name": "nodes:source-sha", "value": source},
            {"name": "nodes:target", "value": target},
            {"name": "nodes:cargo-lock-sha256", "value": inventory["cargo_lock_sha256"]},
            {"name": "nodes:scope", "value": "Cargo normal/build resolution candidate; not binary inventory"},
        ]},
        "components": components,
        "dependencies": [
            {"ref": refs[key], "dependsOn": sorted(refs[d] for d in graph[key])}
            for key in sorted(graph, key=lambda k: refs[k])
        ],
    }
    report = {
        "schema_version": 1, "source_sha": source, "target": target,
        "cargo_lock_sha256": inventory["cargo_lock_sha256"],
        "scope": "default-feature normal/build graph candidate; host/target unification can overinclude",
        "binary_membership_verified": False, "license_approval": False,
        "font_runtime_mpl_source_verified": False, "vulnerability_status": "separate audit required",
        "packages": notices,
        "review_count": sum(bool(row["review_reasons"]) for row in notices),
    }
    return sbom, report


def notice_text(report, load_text):
    lines = [
        "NODES THIRD-PARTY NOTICE CANDIDATE - NOT DISTRIBUTION APPROVAL",
        "Source: " + report["source_sha"], "Target: " + report["target"],
        "Cargo.lock SHA-256: " + report["cargo_lock_sha256"],
        "Retain original license files and docs/THIRD_PARTY_NOTICES.md.",
        "Missing/ambiguous text, license selection, MPL source, fonts and runtime require review.",
        "",
    ]
    included = set()
    for row in report["packages"]:
        lines.extend([
            row["name"] + " " + row["version"],
            "Declared: " + (row["license"]["expression"] or "UNKNOWN"),
            "Review: " + (", ".join(row["review_reasons"]) or "none recorded; not approval"),
        ])
        for evidence in row["checked_in_license_texts"]:
            path = evidence["path"]
            lines.append(path + " : " + evidence["status"])
            if evidence["status"] == "matches_recorded_text_hash" and path not in included:
                data = load_text(path)
                audit.require(hashlib.sha256(data).hexdigest() == evidence["actual_sha256"],
                              "license text changed during report")
                # Preserve original files separately; this is a UTF-8 text rendering only.
                lines.append(data.decode("utf-8", errors="replace"))
                included.add(path)
        lines.append("")
    return ("\n".join(lines) + "\n").encode("utf-8")


def tree(repo, sha, prefix):
    audit.require(SHA.fullmatch(sha) is not None, "use a full commit SHA")
    audit.require(prefix == "." or (
        not prefix.startswith("/") and "\\" not in prefix and ":" not in prefix
        and all(p not in ("", ".", "..") for p in prefix.split("/"))
    ), "invalid tree prefix")
    audit.require(git(repo, "cat-file", "-t", sha).strip() == b"commit", "expected a commit")
    data = git(repo, "--literal-pathspecs", "ls-tree", "-r", "-z", "--full-tree", sha, "--", prefix)
    result = {}
    for record in data.split(b"\0"):
        if not record:
            continue
        header, raw = record.split(b"\t", 1)
        mode, kind, oid = header.decode("ascii").split()
        path = raw.decode("utf-8")
        if prefix != ".":
            audit.require(path.startswith(prefix + "/"), "unexpected tree path")
            path = path[len(prefix) + 1:]
        audit.require(path not in result, "duplicate tree path")
        result[path] = [mode, kind, oid]
    audit.require(bool(result), "empty tree scope; check provenance and prefix")
    return result


def compare(base, local, candidate):
    changes = []
    for path in sorted(set(base) | set(local) | set(candidate)):
        b, l, c = base.get(path), local.get(path), candidate.get(path)
        if b == l == c:
            continue
        if b == c:
            state = "local_only"
        elif l == c:
            state = "already_identical"
        elif b == l:
            state = "upstream_only"
        else:
            state = "overlapping_change_review"
        basename = PurePosixPath(path).name.lower()
        policy = basename.startswith(("license", "licence", "copying", "notice", "copyright")) or basename in (
            "cargo.toml", "cargo.lock", "build.rs", ".gitmodules", "config.toml"
        )
        special = any(entry and entry[0] not in ("100644", "100755") for entry in (b, l, c))
        changes.append({
            "path": path, "base": b, "local": l, "candidate": c, "state": state,
            "policy_file_review": policy, "non_regular_entry_review": special,
        })
    return changes


UPSTREAMS = (
    ("solidcraft", "https://github.com/tangency-labs/solidcraft.git", None),
    ("solidcraft-import-fork", "https://github.com/07egta/melt3D.git",
     "7f18150bdcc156944fee71617705d66213757dab"),
    ("truck", "https://github.com/ricosjp/truck.git", None),
    ("matext4cgmath", "https://github.com/ricosjp/matext4cgmath.git", None),
    ("monstertruck", "https://github.com/virtualritz/monstertruck.git",
     "467ac2f50bdca4dd75c6f3d220909443d8853d04"),
    ("cadmpeg", "https://github.com/cadmpeg/cadmpeg.git",
     "9d7592c64b11bd8dcdac7794087f050506619b75"),
)


def parse_remote_head(raw):
    match = re.fullmatch(rb"([0-9a-f]{40})\tHEAD\r?\n?", raw)
    audit.require(match is not None, "invalid remote HEAD reply")
    return match.group(1).decode("ascii")


def track_upstreams(args):
    root = Path(__file__).resolve().parents[1]
    source = git(root, "rev-parse", "HEAD").decode().strip()
    audit.require(source == args.source, "checkout SHA mismatch")
    rows = []
    for name, url, pin in UPSTREAMS:
        row = {"name": name, "url": url, "recorded_commit": pin, "remote_head": None}
        try:
            # Fixed public HTTPS URLs, read-only refs; never fetch or checkout code.
            candidate = parse_remote_head(git(root, "-c", "credential.helper=",
                                              "ls-remote", "--exit-code", url, "HEAD"))
            row["remote_head"] = candidate
            row["status"] = ("pin_unknown_review" if pin is None else
                             "same_recorded_commit" if candidate == pin else
                             "different_head_review")
        except (OSError, subprocess.SubprocessError, audit.AuditError):
            row["status"] = "lookup_failed"
        rows.append(row)
    report = {"source_sha": source, "scope": "default-branch HEAD signal only; no code fetched",
              "upstreams": rows, "update_performed": False}
    audit.require(not args.output.exists(), "output already exists")
    audit.atomic_write(args.output, audit.serialize(report))
    return int(any(row["status"] == "lookup_failed" for row in rows))


def release(args):
    root = Path(__file__).resolve().parents[1]
    source = git(root, "rev-parse", "HEAD").decode().strip()
    audit.require(source == args.source, "checkout SHA mismatch")
    git(root, "diff", "--exit-code", "HEAD", "--", "Cargo.lock", "Cargo.toml", "crates", "vendor", "licenses")
    tracked = audit.tracked_paths(root)
    lock = audit.repository_bytes(root, "Cargo.lock", tracked)
    full = read_json(args.full)
    filtered = read_json(args.filtered)
    checked, ledgers = audit.checked_in_evidence(root, tracked, audit.lock_inventory(lock))
    inventory = audit.build_inventory(full, lock, checked, ledgers)
    sbom, report = render(full, filtered, inventory, source, args.target)
    # Exact original bytes accompany the rendered NOTICE; tracked source notes
    # provide provenance pointers but are not independent upstream verification.
    evidence = {}
    for row in report["packages"]:
        for item in row["checked_in_license_texts"]:
            if item["status"] != "matches_recorded_text_hash":
                continue
            path = item["path"]
            data = audit.repository_bytes(root, path, tracked)
            audit.require(hashlib.sha256(data).hexdigest() == item["actual_sha256"],
                          "notice hash mismatch")
            evidence[path] = (data, "matches_recorded_text_hash")
            source_note = str(PurePosixPath(path).parent / "SOURCE.txt")
            if source_note in tracked:
                evidence[source_note] = (
                    audit.repository_bytes(root, source_note, tracked),
                    "tracked_source_note_not_independently_verified")
    # These are committed supporting notices, not proof of linked/shipped content.
    support = (
        "LICENSE-MIT", "LICENSE-APACHE", "assets/FONT-LICENSE.txt",
        "docs/THIRD_PARTY_NOTICES.md", "docs/SOLIDCRAFT_CHANGES.md",
        "docs/development/RHINO9_CODEC_VENDOR.md", "vendor/README.md",
        "crates/sc-geom/LICENSE-MIT", "crates/sc-geom/LICENSE-APACHE",
        "crates/sc-kernel/LICENSE-MIT", "crates/sc-kernel/LICENSE-APACHE",
        "crates/sc-sketch/LICENSE-MIT", "crates/sc-sketch/LICENSE-APACHE",
        "vendor/matext4cgmath/LICENSE", "vendor/truck-geometry/LICENSE",
        "vendor/truck-geometry/LICENSE-MONSTERTRUCK", "vendor/truck-meshalgo/LICENSE",
        "vendor/truck-shapeops/LICENSE", "vendor/truck-stepio/LICENSE",
        "licenses/crates/cadmpeg-codec-rhino-0.6.12/LICENSE",
        "licenses/crates/cadmpeg-codec-rhino-0.6.12/SOURCE.txt",
        "licenses/fonts", "licenses/runtime", "licenses/solidcraft-forms",
        "licenses/upstream",
    )
    raw = git(root, "--literal-pathspecs", "ls-tree", "-r", "-z", "--full-tree",
              source, "--", *support)
    for record in raw.split(b"\0"):
        if not record:
            continue
        header, name = record.split(b"\t", 1)
        mode, kind, oid = header.decode("ascii").split()
        path = name.decode("utf-8")
        audit.require(mode in ("100644", "100755") and kind == "blob"
                      and SHA.fullmatch(oid) is not None, "non-regular supporting notice")
        audit.require("\\" not in path and ":" not in path and
                      all(part not in ("", ".", "..") for part in path.split("/")),
                      "unsafe supporting notice path")
        size = int(git(root, "cat-file", "-s", oid).strip())
        audit.require(size <= audit.MAX_TEXT, "supporting notice too large")
        data = git(root, "cat-file", "blob", oid)
        if path in evidence:
            audit.require(evidence[path][0] == data, "conflicting supporting notice")
        else:
            evidence[path] = (data, "tracked_at_source_sha_not_shipment_proof")
    audit.require(sum(len(data) for data, _ in evidence.values()) <= audit.MAX_INPUT,
                  "notice bundle too large")
    report["notice_evidence"] = [
        {"path": path, "sha256": hashlib.sha256(data).hexdigest(), "status": status}
        for path, (data, status) in sorted(evidence.items())
    ]
    report["missing_support_paths"] = [
        prefix for prefix in support
        if not any(p == prefix or p.startswith(prefix + "/") for p in evidence)
    ]
    text = notice_text(report, lambda path: audit.repository_bytes(root, path, tracked))
    audit.require(len(text) <= audit.MAX_INPUT, "NOTICE rendering too large")
    args.output.mkdir(parents=True, exist_ok=False)
    for path, (data, _) in sorted(evidence.items()):
        audit.atomic_write(args.output / "license-evidence" / path, data)
    audit.atomic_write(args.output / "sbom.cdx.json", audit.serialize(sbom))
    audit.atomic_write(args.output / "license-report.json", audit.serialize(report))
    audit.atomic_write(args.output / "NOTICE.txt", text)


class Tests(unittest.TestCase):
    def test_graph_and_determinism(self):
        def node(key, deps):
            return {"id": key, "features": [], "deps": [
                {"pkg": dest, "dep_kinds": [{"kind": kind}]} for dest, kind in deps
            ]}
        pkgs = [{"id": k, "name": k, "version": "1", "source": None}
                for k in ("nodes", "lib", "build", "dev", "other")]
        full = {"packages": pkgs, "workspace_members": ["nodes"]}
        filtered = {"version": 1, "packages": pkgs, "resolve": {"nodes": [
            node("nodes", [("lib", None), ("build", "build"), ("dev", "dev")]),
            node("lib", []), node("build", []), node("dev", []), node("other", [])
        ]}}
        rows = [{
            "name": p["name"], "version": p["version"], "source": audit.source_evidence(None),
            "license": {"expression": "MIT"}, "checksum": None, "review_reasons": ["missing"],
            "checked_in_license_texts": []
        } for p in pkgs]
        inv = {"packages": rows, "cargo_lock_sha256": "a" * 64}
        first = render(full, filtered, inv, "b" * 40, TARGETS[0])
        self.assertEqual({p["name"] for p in first[0]["components"]}, {"nodes", "lib", "build"})
        self.assertEqual(first[1]["review_count"], 3)
        self.assertIn(b"NOT DISTRIBUTION APPROVAL", notice_text(first[1], lambda _: b""))
        filtered["resolve"]["nodes"].reverse()
        self.assertEqual(first, render(full, filtered, inv, "b" * 40, TARGETS[0]))
        filtered["resolve"]["nodes"].pop(2)  # remove build
        with self.assertRaises(audit.AuditError):
            render(full, filtered, inv, "b" * 40, TARGETS[0])

    def test_upstream_conflict_and_policy(self):
        def blob(s):
            return ["100644", "blob", s]
        base = {"a": blob("1"), "LICENSE": blob("1"), "deleted": blob("1")}
        local = {"a": blob("2"), "LICENSE": blob("1"), "deleted": blob("1")}
        candidate = {"a": blob("3"), "LICENSE": blob("2"), "new": ["120000", "blob", "1"]}
        rows = {r["path"]: r for r in compare(base, local, candidate)}
        self.assertEqual(rows["a"]["state"], "overlapping_change_review")
        self.assertTrue(rows["LICENSE"]["policy_file_review"])
        self.assertEqual(rows["deleted"]["candidate"], None)
        self.assertTrue(rows["new"]["non_regular_entry_review"])

    def test_remote_head_validation(self):
        self.assertEqual(parse_remote_head(b"a" * 40 + b"\tHEAD\n"), "a" * 40)
        for raw in (b"", b"123\tHEAD\n", b"a" * 40 + b"\trefs/heads/main\n",
                    b"a" * 40 + b"\tHEAD\nextra"):
            with self.assertRaises(audit.AuditError):
                parse_remote_head(raw)

    def test_real_git_tree_comparison(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git(root, "init", "-q")
            git(root, "config", "user.name", "NODES test")
            git(root, "config", "user.email", "nodes-test@example.invalid")
            git(root, "config", "commit.gpgsign", "false")
            part = root / "part"
            part.mkdir()
            (part / "LICENSE").write_bytes(b"old")
            (part / "file").write_bytes(b"base")
            git(root, "add", "--", "part")
            git(root, "commit", "-qm", "base")
            base = git(root, "rev-parse", "HEAD").decode().strip()
            (part / "file").write_bytes(b"local")
            git(root, "add", "--", "part")
            git(root, "commit", "-qm", "local")
            local = git(root, "rev-parse", "HEAD").decode().strip()
            (part / "file").write_bytes(b"candidate")
            (part / "LICENSE").write_bytes(b"new")
            git(root, "add", "--", "part")
            git(root, "commit", "-qm", "candidate")
            candidate = git(root, "rev-parse", "HEAD").decode().strip()
            rows = {r["path"]: r for r in compare(tree(root, base, "part"),
                    tree(root, local, "part"), tree(root, candidate, "part"))}
            self.assertEqual(rows["file"]["state"], "overlapping_change_review")
            self.assertTrue(rows["LICENSE"]["policy_file_review"])
            self.assertEqual(git(root, "rev-parse", "HEAD").decode().strip(), candidate)

    def test_notice_rejects_changed_text(self):
        report = {"source_sha": "a" * 40, "target": TARGETS[0], "cargo_lock_sha256": "b" * 64,
                  "packages": [{"name": "dep", "version": "1", "license": {"expression": "MIT"},
                                "review_reasons": [], "checked_in_license_texts": [
                                    {"path": "licenses/x", "status": "matches_recorded_text_hash",
                                     "actual_sha256": hashlib.sha256(b"original").hexdigest()}
                                ]}]}
        self.assertIn(b"original", notice_text(report, lambda _: b"original"))
        with self.assertRaises(audit.AuditError):
            notice_text(report, lambda _: b"changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("self-test")
    r = sub.add_parser("release")
    for name in ("full", "filtered", "output"):
        r.add_argument("--" + name, type=Path, required=True)
    r.add_argument("--source", required=True)
    r.add_argument("--target", choices=TARGETS, required=True)
    t = sub.add_parser("track-upstreams")
    t.add_argument("--source", required=True)
    t.add_argument("--output", type=Path, required=True)
    u = sub.add_parser("upstream")
    for name in ("upstream-repo", "local-repo", "output"):
        u.add_argument("--" + name, type=Path, required=True)
    for name in ("base", "local", "candidate", "upstream-path", "local-path"):
        u.add_argument("--" + name, required=True)
    args = parser.parse_args()
    if args.command == "self-test":
        return 0 if unittest.TextTestRunner().run(
            unittest.defaultTestLoader.loadTestsFromTestCase(Tests)).wasSuccessful() else 1
    if args.command == "release":
        release(args)
    elif args.command == "track-upstreams":
        return track_upstreams(args)
    else:
        base = tree(args.upstream_repo, args.base, args.upstream_path)
        local = tree(args.local_repo, args.local, args.local_path)
        candidate = tree(args.upstream_repo, args.candidate, args.upstream_path)
        report = {
            "base": args.base, "local": args.local, "candidate": args.candidate,
            "upstream_path": args.upstream_path, "local_path": args.local_path,
            "status": "review_required_no_update_performed", "changes": compare(base, local, candidate),
        }
        audit.require(not args.output.exists(), "output already exists")
        audit.atomic_write(args.output, audit.serialize(report))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
