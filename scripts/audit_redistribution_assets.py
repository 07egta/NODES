#!/usr/bin/env python3
"""Read-only Git/Windows package attribution evidence; never legal clearance."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path, PurePosixPath
import re
import stat
import struct
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
NOTICE = "licenses/WINDOWS-REDISTRIBUTION-NOTICE.txt"
LOCAL = "licenses/local-code/"
OPEN_SAMPLE = "tests/fixtures/opennurbs/v7_my_mesh.3dm"
OPEN_LICENSE = "docs/development/license-evidence/opennurbs-LICENSE.txt"
FONT = "assets/MorphletJP.ttf"
HEX = re.compile(r"^[0-9a-f]{40}$")
MAX = 32 * 1024 * 1024
MEDIA = {".ttf", ".otf", ".ttc", ".woff", ".woff2", ".png", ".jpg", ".jpeg",
         ".gif", ".webp", ".svg", ".ico", ".bmp", ".avif", ".mp4", ".wav"}
NATIVE = {".c", ".cc", ".cpp", ".cxx", ".h", ".hpp", ".dll", ".exe",
          ".lib", ".a", ".so", ".dylib", ".obj", ".pdb", ".wasm"}
MODEL = {".morph", ".morphpart", ".3dm", ".gh", ".ghx", ".step", ".stp",
         ".iges", ".igs", ".stl", ".3mf", ".ply", ".obj", ".glb", ".gltf",
         ".dxf", ".dwg", ".e57", ".fbx", ".usd", ".usdz", ".gcode"}
COPIES = {
    LOCAL + "SolidCraft-LICENSE-MIT.txt":
        [f"crates/sc-{x}/LICENSE-MIT" for x in ("geom", "kernel", "sketch")],
    LOCAL + "SolidCraft-and-Truck-LICENSE-APACHE.txt":
        [f"crates/sc-{x}/LICENSE-APACHE" for x in ("geom", "kernel", "sketch")]
        + [f"vendor/truck-{x}/LICENSE" for x in ("geometry", "meshalgo", "shapeops", "stepio")],
    LOCAL + "matext4cgmath-LICENSE.txt": ["vendor/matext4cgmath/LICENSE"],
    LOCAL + "Monstertruck-LICENSE.txt": ["vendor/truck-geometry/LICENSE-MONSTERTRUCK"],
    LOCAL + "SOLIDCRAFT-CHANGES.md": ["docs/SOLIDCRAFT_CHANGES.md"],
    LOCAL + "VENDOR-CHANGES.md": ["vendor/README.md"],
    "licenses/fonts/Noto-Sans-JP-OFL.txt": ["assets/FONT-LICENSE.txt"],
}
PINNED = {
    OPEN_SAMPLE: "2005fa39bbed5dace1dba3db5c494557289331c3",
    OPEN_LICENSE: "101db5f8f5b99e27d7142bc1074c8159924e68de",
}
RHINO_SHA256 = {
    "tests/fixtures/rhino/box_rhino8_a80.3dm":
        "3f44542f79a087e342b3be4d191e087a8ec663cb26a62808c4b399ff21bf5b91",
    "tests/fixtures/rhino/sheet_rhino8_a80.3dm":
        "87490249a7a6c03d9efc12dcfddaf3c66520550ba9c47b5214613c84abc7c7c1",
    "tests/fixtures/rhino/control_rhino_box_a70.3dm":
        "4be91ba9b54877e958f6cab4ead4fdc630db11170656c7605c64de80c6e771a5",
}
REQUIRED = {
    "LICENSE-MIT", "LICENSE-APACHE", NOTICE, *COPIES,
    "licenses/crates/cadmpeg-codec-rhino-0.6.12/LICENSE",
    "licenses/crates/cadmpeg-codec-rhino-0.6.12/SOURCE.txt",
    "licenses/crates/smartstring-1.0.1/SOURCE.txt",
    "licenses/crates/smartstring-1.0.1/LICENCE.md",
    "licenses/crates/smartstring-1.0.1/COPYRIGHT.txt",
    "licenses/solidcraft-forms/LICENSE-MIT",
    "licenses/runtime/Rust-1.100.0-COPYRIGHT-library.html",
    "licenses/runtime/LLVM-LICENSE.TXT",
    "licenses/windows-dependency-audit.json",
    "licenses/additional-dependency-audit.json",
    *("licenses/crates/epaint_default_fonts-0.33.3/fonts/" + n for n in (
        "Hack-Regular.txt", "OFL.txt", "UFL.txt", "emoji-icon-font-mit-license.txt")),
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args], timeout=60)


def git_blob(data):
    return hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()


def git_tree():
    source = git("rev-parse", "HEAD").decode().strip()
    require(HEX.fullmatch(source), "invalid checkout SHA")
    entries = {}
    for record in git("ls-tree", "-r", "-z", "--full-tree", source).split(b"\0"):
        if not record:
            continue
        header, name = record.split(b"\t", 1)
        mode, kind, sha = header.decode("ascii").split()
        path = name.decode("utf-8")
        require(path not in entries, "duplicate tree path")
        entries[path] = {"mode": mode, "kind": kind, "blob": sha}
    return source, entries


def regular(entries, path):
    row = entries.get(path, {})
    require(row.get("kind") == "blob" and row.get("mode") in ("100644", "100755"),
            "missing/non-regular tracked evidence: " + path)
    return row["blob"]


def read_blob(entries, path):
    sha = regular(entries, path)
    size = int(git("cat-file", "-s", sha))
    require(0 <= size <= MAX, "oversize evidence: " + path)
    data = git("cat-file", "blob", sha)
    require(len(data) == size and git_blob(data) == sha, "blob mismatch: " + path)
    return data


def copied_evidence(entries):
    for path in sorted(REQUIRED):
        regular(entries, path)
    pairs = []
    for dest, sources in sorted(COPIES.items()):
        for src in sources:
            require(regular(entries, dest) == regular(entries, src),
                    f"attribution copy drift: {src} -> {dest}")
            pairs.append({"source": src, "packaged": dest, "blob": regular(entries, src)})
    for path, sha in PINNED.items():
        require(regular(entries, path) == sha, "pinned upstream evidence drift: " + path)
    return pairs


def category(path):
    p = PurePosixPath(path)
    ext = p.suffix.lower()
    if path.startswith("licenses/") or path == OPEN_LICENSE:
        return None
    if ext in MEDIA:
        return "font" if ext in {".ttf", ".otf", ".ttc", ".woff", ".woff2"} else "media"
    if "fixtures" in p.parts or "fixture" in p.parts or path.startswith("tests/") and ext in MODEL:
        return "fixture"
    if path.startswith("examples/") and ext not in {".md", ".rs"}:
        return "example"
    if ext in MODEL and ext != ".obj":
        return "model_or_data"
    if ext in NATIVE:
        return "native_candidate"
    if path.startswith("assets/") and ext not in {".txt", ".md"}:
        return "asset"
    return None


def asset_row(path, row):
    kind = category(path)
    if kind is None:
        return None
    status = "unreviewed"
    evidence = None
    if path == FONT:
        status = "declared_ofl_internal_name_verified_upstream_pin_pending"
        evidence = "docs/THIRD_PARTY_NOTICES.md; licenses/fonts/Noto-Sans-JP-OFL.txt"
    elif path == OPEN_SAMPLE:
        status = "upstream_blob_matches_sample_permission_pending"
        evidence = OPEN_LICENSE
    elif path in RHINO_SHA256:
        status = "generation_documented_redistribution_pending"
        evidence = "tests/import_3dm_brep_tests.rs"
    elif path in ("tests/fixtures/step/foreign-full-cylinder.step",
                  "tests/fixtures/step/foreign-tilted-cylinder.step"):
        status = "generator_header_only_redistribution_pending"
        evidence = "STEP header: Open CASCADE STEP processor 7.8"
    if row["mode"] not in ("100644", "100755") or row["kind"] != "blob":
        status = "non_regular_review_required"
    static = path.startswith("examples/") and (
        path.endswith(".morph") or path == "examples/interop/ai-vase.json")
    dev = path.startswith(("examples/", "docs/"))
    return {"path": path, "category": kind, **row, "status": status,
            "evidence": evidence, "static_payload_path_expected": static,
            "development_payload_path_expected": dev,
            "possible_embedded_asset": path.startswith(("assets/", "src/")) or "/src/" in path}


def lock_report(entries):
    data = read_blob(entries, "Cargo.lock")
    packages = tomllib.loads(data.decode("utf-8"))["package"]
    native = re.compile(r"(-sys$|^windows($|[-_])|^cc$|^cmake$|^pkg-config$|^bindgen$|^libc$|^wgpu|^manifold)")
    return {"sha256": hashlib.sha256(data).hexdigest(), "total": len(packages),
            "registry": sum(p.get("source", "").startswith(("registry+", "sparse+")) for p in packages),
            "path_or_workspace": [dict(name=p["name"], version=p["version"])
                                  for p in packages if not p.get("source")],
            "native_name_candidates_not_link_proof": [
                dict(name=p["name"], version=p["version"]) for p in packages if native.search(p["name"])]}


def font_evidence(entries):
    # SFNT name-table inspection uses only stdlib; do not execute or load the font.
    data = read_blob(entries, FONT)
    def u16(pos):
        return struct.unpack_from(">H", data, pos)[0]
    def u32(pos):
        return struct.unpack_from(">I", data, pos)[0]
    require(len(data) >= 12 and data[:4] == b"\x00\x01\x00\x00", "unsupported TTF header")
    count = u16(4)
    require(0 < count <= 256 and 12 + 16 * count <= len(data), "invalid SFNT directory")
    tables = {}
    for i in range(count):
        j = 12 + i * 16
        tag = data[j:j+4].decode("ascii")
        off, size = u32(j+8), u32(j+12)
        require(tag not in tables and off + size <= len(data), "invalid SFNT table")
        tables[tag] = (off, size)
    require("name" in tables, "font name table absent")
    off, size = tables["name"]
    end = off + size
    require(size >= 6, "truncated name table")
    records, storage = u16(off+2), off + u16(off+4)
    require(records <= 4096 and off + 6 + 12*records <= storage <= end, "invalid name table")
    names = []
    for i in range(records):
        j = off + 6 + 12*i
        platform, encoding, language, ident, length, start = struct.unpack_from(">6H", data, j)
        start += storage
        require(start + length <= end, "name record outside table")
        if ident not in (0, 1, 2, 4, 6, 13, 14, 16, 17, 21, 22):
            continue
        if platform not in (0, 3):
            # Do not assume an encoding for legacy platform records.
            names.append(dict(platform=platform, encoding=encoding, language=language, id=ident,
                              value=None, status="encoding_review_required"))
            continue
        value = data[start:start+length].decode("utf-16-be")
        names.append(dict(platform=platform, encoding=encoding, language=language, id=ident, value=value))
    families = sorted({x["value"] for x in names if x["id"] in (1, 4, 6, 16, 21) and x["value"]})
    require(families, "no decodable family names")
    return {"path": FONT, "blob": regular(entries, FONT), "sha256": hashlib.sha256(data).hexdigest(),
            "names": names, "family_names": families,
            "reserved_source_in_decoded_family_names": any("source" in x.casefold() for x in families),
            "fvar_present": "fvar" in tables, "upstream_pin_verified": False}


def inventory(source, entries):
    copies = copied_evidence(entries)
    for path, expected in RHINO_SHA256.items():
        require(hashlib.sha256(read_blob(entries, path)).hexdigest() == expected,
                "Rhino generation fixture hash drift: " + path)
    rows = [r for path, row in sorted(entries.items()) if (r := asset_row(path, row))]
    return {"schema": 1, "source_sha": source, "release_ready": False,
            "decision": "HOLD_PENDING_RIGHTS_AND_FINAL_BINARY_REVIEW",
            "asset_inventory_scope": "tracked path/extension candidates, not exhaustive copyright discovery",
            "copied_attribution": copies, "assets": rows, "lock": lock_report(entries),
            "font": font_evidence(entries),
            "asset_count": len(rows),
            "static_path_candidates": sum(r["static_payload_path_expected"] for r in rows),
            "development_path_candidates": sum(r["development_payload_path_expected"] for r in rows),
            "native_review": ["MSVC static/dynamic CRT and toolset", "Rust std/LLVM version",
                              "NSIS stubs/plugins", "native code in crates/build scripts",
                              "GPU/OS dynamic loading; PE import list not complete"]}


def zip_name(name):
    parts = name.split("/")
    require(name and not any(c in name for c in "\\:\0") and
            all(p not in ("", ".", "..") and not p.endswith((" ", ".")) for p in parts),
            "unsafe ZIP path: " + repr(name))
    return name


def read_zip(z, info):
    require(0 <= info.file_size <= MAX, "oversize ZIP evidence: " + info.filename)
    return z.read(info)


def audit_zip(path, source, entries):
    with zipfile.ZipFile(path) as z:
        members = {}
        folded = set()
        for info in z.infolist():
            name = zip_name(info.filename.rstrip("/") if info.is_dir() else info.filename)
            mode = (info.external_attr >> 16) & 0o170000
            require(mode in (0, stat.S_IFREG, stat.S_IFDIR), "non-regular ZIP member: " + name)
            require(name.casefold() not in folded, "case-colliding ZIP member: " + name)
            folded.add(name.casefold())
            if not info.is_dir():
                require(mode != stat.S_IFDIR, "directory mode on ZIP file: " + name)
                members[name] = info
        candidates = set(members) & {"MANIFEST.json", "BUILD-MANIFEST.json"}
        require(len(candidates) == 1, "ambiguous/missing build manifest")
        manifest_name = next(iter(candidates))
        manifest = json.loads(read_zip(z, members[manifest_name]))
        static = manifest_name == "MANIFEST.json"
        require(manifest.get("source" if static else "source_sha") == source,
                "package is not from exact checkout SHA")
        required = REQUIRED | {p for p in entries if p.startswith("licenses/")}
        records = []
        for name in sorted(required):
            require(name in members, "missing packaged notice: " + name)
            data = read_zip(z, members[name])
            expected = regular(entries, name)
            actual = git_blob(data)
            # Record checkout CRLF conversion explicitly, never call it byte-identical.
            if actual != expected:
                canonical = data.replace(b"\r\n", b"\n")
                require(git_blob(canonical) == expected and name.lower().endswith(
                    (".txt", ".md", ".json", ".html", ".htm", ".mit", ".apache"))
                    or git_blob(canonical) == expected and
                    PurePosixPath(name).name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "UNLICENSE", "AUTHORS")),
                    "altered packaged notice: " + name)
                status = "crlf_conversion_only"
            else:
                status = "byte_identical"
            records.append({"path": name, "status": status, "sha256": hashlib.sha256(data).hexdigest()})
        assets = []
        for name in sorted(members):
            if category(name) is None and name != "NODES.ico":
                continue
            row = entries.get(name)
            record = {"path": name, "tracked_source": row is not None,
                      "source_blob": row["blob"] if row else None, "bytes": members[name].file_size,
                      "status": (asset_row(name, row) or {}).get("status", "generated_or_untracked_review_required") if row else "generated_or_untracked_review_required"}
            if members[name].file_size <= MAX and (row or name == "NODES.ico"):
                data = read_zip(z, members[name])
                record["sha256"] = hashlib.sha256(data).hexdigest()
                if row:
                    expected = regular(entries, name)
                    if git_blob(data) == expected:
                        record["payload_bytes"] = "byte_identical"
                    elif PurePosixPath(name).suffix.lower() in {".morph", ".ghx", ".json", ".step", ".stp", ".svg", ".gcode", ".stl"} and git_blob(data.replace(b"\r\n", b"\n")) == expected:
                        record["payload_bytes"] = "crlf_conversion_only"
                    else:
                        record["payload_bytes"] = "tracked_asset_bytes_mismatch"
                else:
                    record["payload_bytes"] = "generated_unverified"
            else:
                record["payload_bytes"] = "not_checked"
            assets.append(record)
        expected_assets = {
            p for p, row in entries.items() if (r := asset_row(p, row)) and
            r["static_payload_path_expected" if static else "development_payload_path_expected"]
        }
        return {"source_sha": source, "kind": "static_candidate" if static else "development",
                "notice_records": records, "asset_candidates_in_zip": assets,
                "missing_expected_asset_paths": sorted(expected_assets - set(members)),
                "tests_fixture_payload_paths": sorted(p for p in members if p.startswith("tests/fixtures/")),
                "release_ready": False,
                "scope": "notice bytes and asset membership only; full manifest/PE/installer QA separate"}


def stage_test(source, entries):
    spec = importlib.util.spec_from_file_location("existing_windows_packer", ROOT / "scripts/windows_distribution.py")
    require(spec is not None and spec.loader is not None, "cannot import existing packer")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        bins = root / "bins"
        bins.mkdir()
        # Model the three distributed bin targets only; no real build or Cargo required.
        targets = ("NODES", "nodes-cli", "nodes-agent")
        metadata = root / "metadata.json"
        metadata.write_text(json.dumps({
            "packages": [{"id": "fixture", "name": "nodes",
                          "targets": [{"name": t, "kind": ["bin"]} for t in targets]}],
            "workspace_members": ["fixture"],
        }), encoding="utf-8")
        for name in targets:
            (bins / f"{name}.exe").write_bytes(module.synthetic_pe())
        module.prepare(bins, root / "package", source[:12], source, metadata, require_agent=True)
        archive = root / "package" / f"NODES-{source[:12]}-Windows-x64.zip"
        report = audit_zip(archive, source, entries)
        with zipfile.ZipFile(archive) as z:
            manifest = json.loads(z.read("MANIFEST.json"))
            # Keep duplicates, and count mixed-case Windows extensions as executable.
            expected = sorted(f"{name}.exe" for name in targets)
            staged = sorted(n for n in z.namelist() if n.casefold().endswith(".exe"))
            listed = sorted(r["path"] for r in manifest["files"]
                            if r["path"].casefold().endswith(".exe"))
            require(type(manifest["schema"]) is int and manifest["schema"] == 2
                    and manifest["agent_available"] is True and staged == listed == expected,
                    "synthetic executable inventory mismatch")
        report["synthetic_metadata"] = True
        for record in report["notice_records"]:
            require(record["status"] == "byte_identical", "synthetic checkout notice not exact")
        include = (root / "package" / "payload.nsh").read_text(encoding="utf-8-sig")
        for name in REQUIRED:
            win = name.replace("/", "\\")
            require('File "${PAYLOAD}\\' + win + '"' in include, "missing NSIS inclusion: " + name)
        require(not report["tests_fixture_payload_paths"], "tests-only fixture leaked to static candidate")
        require(not report["missing_expected_asset_paths"], "synthetic staging omitted expected asset")
        require(all(x["payload_bytes"] == "byte_identical" for x in report["asset_candidates_in_zip"]
                    if x["tracked_source"]), "synthetic staged asset drift")
        report["synthetic_pe_only"] = True
        report["installer_executed"] = False
        return report


def self_test():
    # Test the real evidence comparison and refusal without an actual Windows binary.
    data = b"test notice\n"
    blob = git_blob(data)
    original = {p: {"blob": blob, "mode": "100644", "kind": "blob"} for p in REQUIRED}
    example = "examples/unknown.morph"
    original[example] = {"blob": blob, "mode": "100644", "kind": "blob"}
    source = "a" * 40
    with tempfile.TemporaryDirectory() as td:
        path = Path(td) / "candidate.zip"
        def create(wrong_sha=False, omit=False, corrupt=False, collision=False):
            with zipfile.ZipFile(path, "w") as z:
                z.writestr("MANIFEST.json", json.dumps({"source": "b" * 40 if wrong_sha else source}))
                for i, p in enumerate(sorted(REQUIRED)):
                    if i == 0 and omit:
                        continue
                    z.writestr(p, b"tampered" if i == 0 and corrupt else data)
                z.writestr(example, b"altered asset")
                if collision:
                    z.writestr(NOTICE.upper(), data)
        create()
        result = audit_zip(path, source, original)
        require(len(result["notice_records"]) == len(REQUIRED), "positive ZIP")
        require(result["asset_candidates_in_zip"][0]["payload_bytes"] == "tracked_asset_bytes_mismatch", "asset drift not reported")
        for option in ("wrong_sha", "omit", "corrupt", "collision"):
            create(**{option: True})
            try:
                audit_zip(path, source, original)
            except ValueError:
                pass
            else:
                raise AssertionError("negative accepted: " + option)
    for unsafe in ("../x", "/x", "C:x", "a\\b", "a//b", "a/..", "a/ "):
        try:
            zip_name(unsafe)
        except ValueError:
            pass
        else:
            raise AssertionError("unsafe path accepted: " + unsafe)
    require(asset_row("examples/unknown.morph", {"blob": blob, "mode": "100644", "kind": "blob"})["status"] == "unreviewed",
            "unknown rights treated as cleared")
    print("self-test: positive ZIP, 4 ZIP negatives, 7 unsafe paths, unknown-rights default PASS")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--self-test", action="store_true")
    p.add_argument("--stage-test", action="store_true")
    p.add_argument("--zip", type=Path)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    if a.self_test:
        self_test()
        if not (a.output or a.stage_test or a.zip):
            return
    source, entries = git_tree()
    report = inventory(source, entries)
    if a.stage_test:
        report["synthetic_package"] = stage_test(source, entries)
    if a.zip:
        report["actual_package_notice_check"] = audit_zip(a.zip, source, entries)
    raw = json.dumps(report, indent=2, ensure_ascii=False, sort_keys=True) + "\n"
    if a.output:
        a.output.write_text(raw, encoding="utf-8")
    else:
        print(raw)
    print(f"{source}: {report['asset_count']} tracked asset candidates; public redistribution HOLD")


if __name__ == "__main__":
    main()
