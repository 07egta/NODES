"""Read-only evidence for real candidate build-slot upgrades (developer QA only)."""
import argparse
import hashlib
import json
import ntpath
import os
from pathlib import Path
import re
import subprocess

PHASES = {"old": ("old",), "both": ("old", "new"), "new": ("new",)}
SETTINGS = ("settings.txt", "favorites.json")
# Shown name of the program: the current one, then the one before December 2026.
BRANDS = ("NODES3D", "NODES")
PS_READ = r"""
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:NODES_QA_LINK)
@{target=$s.TargetPath; arguments=$s.Arguments; working_directory=$s.WorkingDirectory;
  icon=$s.IconLocation} | ConvertTo-Json -Compress
"""


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    require(path.is_file() and not path.is_symlink(), f"Missing or non-regular file: {path}")
    h = hashlib.sha256()
    size = 0
    with path.open("rb") as stream:
        for data in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(data)
            size += len(data)
    return {"sha256": h.hexdigest(), "bytes": size}


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def norm(path):
    require(isinstance(path, str) and ntpath.isabs(path), f"Expected absolute Windows path: {path!r}")
    return ntpath.normcase(ntpath.normpath(path))


def same(left, right):
    return norm(left) == norm(right)


def sources(old, new):
    require(all(isinstance(s, str) and re.fullmatch("[0-9a-f]{40}", s) for s in (old, new)),
            "Provide two full source SHAs from the published artifacts")
    require(old[:12] != new[:12], "Require distinct real build slots; same-source test slots are insufficient")
    return {"old": old, "new": new}


def read_shortcut(path):
    require(path.is_file() and not path.is_symlink(), f"Missing shortcut: {path}")
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    env = dict(os.environ, NODES_QA_LINK=str(path))
    result = subprocess.run([str(ps), "-NoProfile", "-NonInteractive", "-Command", PS_READ],
                            env=env, check=True, capture_output=True, encoding="utf-8", timeout=30)
    return json.loads(result.stdout)


def record_slot(root, programs, source, present):
    build = source[:12]
    folder = root / build
    manifest_path = folder / "MANIFEST.json"
    if not present:
        names = [folder / f"{b}.exe" for b in BRANDS] + [programs / f"{b} ({build}).lnk" for b in BRANDS]
        require(not any(p.exists() or p.is_symlink() for p in [manifest_path, *names]),
                f"Unexpected installed files or shortcut for {build}")
        return None
    manifest_hash = digest(manifest_path)
    manifest = load(manifest_path)
    require(manifest["source"] == source and manifest["build_id"] == build,
            f"Manifest identity mismatch: {build}")
    require(digest(manifest_path) == manifest_hash, "Manifest changed during capture")
    shipped = {e["path"] for e in manifest["files"]}
    brand = next((b for b in BRANDS if f"{b}.exe" in shipped), BRANDS[0])
    exe = folder / f"{brand}.exe"
    link = programs / f"{brand} ({build}).lnk"
    entries = [e for e in manifest["files"] if e["path"] == exe.name]
    exe_hash = digest(exe)
    require(len(entries) == 1 and all(entries[0][k] == v for k, v in exe_hash.items()),
            f"Installed executable does not match manifest: {build}")
    shortcut = read_shortcut(link)
    require(same(shortcut["target"], str(exe)) and shortcut["arguments"] == "",
            f"Wrong shortcut target/arguments: {link}")
    return {"source": source, "build_id": build, "version": manifest.get("version"),
            "manifest": manifest_hash, "exe": exe_hash, "link": str(link), "shortcut": shortcut}


def capture(phase, old, new, projects):
    require(os.name == "nt", "Capture needs a Windows VM; comparison can run anywhere")
    identity = sources(old, new)
    local = Path(os.environ["LOCALAPPDATA"]).resolve(strict=True)
    # Ask the OS for the current user's Programs folder (may be redirected).
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    result = subprocess.run([str(ps), "-NoProfile", "-NonInteractive", "-Command",
                             "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false);"
                             "[Environment]::GetFolderPath('Programs')"],
                            check=True, capture_output=True, encoding="utf-8", timeout=30)
    programs = Path(result.stdout.strip()).resolve(strict=True)
    root = local / "Programs/NODES"
    settings = local / "NODES"
    assets = {norm(str(settings / name)): digest(settings / name) for name in SETTINGS}
    project_paths = []
    for path in projects:
        path = path.resolve(strict=True)
        require(path.suffix.casefold() == ".morph", f"Use an actual .morph project: {path}")
        require(not path.is_relative_to(root.resolve()), f"Project inside installation tree: {path}")
        key = norm(str(path))
        require(key not in assets, f"Duplicate asset: {path}")
        assets[key] = digest(path)
        project_paths.append(key)
    require(project_paths, "At least one user-created project is required")
    slots = {role: record_slot(root, programs, source, role in PHASES[phase])
             for role, source in identity.items()}
    return {"schema": 1, "phase": phase, "sources": identity,
            "local": str(local), "programs": str(programs), "projects": sorted(project_paths),
            "assets": assets, "slots": slots}


def valid_digest(value):
    return (isinstance(value, dict) and set(value) == {"sha256", "bytes"}
            and isinstance(value["sha256"], str) and re.fullmatch("[0-9a-f]{64}", value["sha256"])
            and type(value["bytes"]) is int and value["bytes"] >= 0)


def validate(snapshot, phase, identity):
    require(snapshot["schema"] == 1 and snapshot["phase"] == phase and snapshot["sources"] == identity,
            f"Wrong stage or source identity: {phase}")
    local, programs = snapshot["local"], snapshot["programs"]
    norm(local)
    norm(programs)
    projects = snapshot["projects"]
    require(isinstance(projects, list) and projects and len(set(projects)) == len(projects)
            and all(p == norm(p) and p.endswith(".morph") for p in projects), "Missing or invalid project inventory")
    root = ntpath.join(local, "Programs", "NODES")
    require(all(not p.startswith(norm(root) + "\\") for p in projects), "Project inside installation tree")
    expected = set(projects) | {norm(ntpath.join(local, "NODES", name)) for name in SETTINGS}
    assets = snapshot["assets"]
    require(set(assets) == expected and all(valid_digest(x) for x in assets.values()),
            "Incomplete or invalid asset inventory")
    require(set(snapshot["slots"]) == set(identity), "Incomplete slot inventory")
    for role, source in identity.items():
        record = snapshot["slots"][role]
        if role not in PHASES[phase]:
            require(record is None, f"{role} slot must be absent in {phase}")
            continue
        build = source[:12]
        require(record is not None and record["source"] == source and record["build_id"] == build,
                f"Wrong {role} slot in {phase}")
        require(valid_digest(record["manifest"]) and valid_digest(record["exe"]), "Invalid binary evidence")
        shortcut = record["shortcut"]
        brand = next((b for b in BRANDS if same(record["link"], ntpath.join(programs, f"{b} ({build}).lnk"))), None)
        require(brand is not None, "Wrong shortcut name")
        require(same(shortcut["target"], ntpath.join(root, build, f"{brand}.exe"))
                and shortcut["arguments"] == "", f"Wrong {role} shortcut target/arguments")
        require(set(shortcut) == {"target", "arguments", "working_directory", "icon"}
                and all(isinstance(v, str) for v in shortcut.values()), "Incomplete shortcut properties")
        version = record["version"]
        require(version is None or (isinstance(version, str) and bool(version.strip())), "Invalid version metadata")


def compare(before, installed, removed):
    identity = sources(before["sources"]["old"], before["sources"]["new"])
    for snapshot, phase in zip((before, installed, removed), PHASES):
        validate(snapshot, phase, identity)
        require(same(snapshot["local"], before["local"]) and same(snapshot["programs"], before["programs"]),
                "Different user/profile folder")
        require(snapshot["projects"] == before["projects"], "Different project inventory")
        for path, record in before["assets"].items():
            require(snapshot["assets"].get(path) == record, f"Asset changed or missing in {phase}: {path}")
    require(before["slots"]["old"] == installed["slots"]["old"], "Old executable or shortcut changed")
    require(installed["slots"]["new"] == removed["slots"]["new"], "New executable or shortcut changed")
    old_version = before["slots"]["old"]["version"]
    new_version = installed["slots"]["new"]["version"]
    return {"result": "PASS", "scope": "snapshot comparison only; not GUI or install execution",
            "sources": identity, "asset_count": len(before["assets"]),
            "distinct_source_upgrade": "PASS",
            "distinct_declared_product_versions": "PASS" if old_version and new_version and
            old_version != new_version else "NOT_VERIFIED",
            "interactive_gui": "NOT_VERIFIED", "setting_restore": "NOT_VERIFIED"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    c = sub.add_parser("capture")
    c.add_argument("--phase", required=True, choices=PHASES)
    c.add_argument("--old", required=True)
    c.add_argument("--new", required=True)
    c.add_argument("--project", required=True, action="append", type=Path)
    c.add_argument("--output", required=True, type=Path)
    v = sub.add_parser("compare")
    v.add_argument("before", type=Path)
    v.add_argument("installed", type=Path)
    v.add_argument("removed", type=Path)
    args = parser.parse_args()
    if args.command == "capture":
        result = capture(args.phase, args.old, args.new, args.project)
        # Exclusive creation: do not overwrite previous evidence or user files.
        with args.output.open("x", encoding="utf-8") as out:
            json.dump(result, out, ensure_ascii=False, indent=2)
            out.write("\n")
    else:
        result = compare(load(args.before), load(args.installed), load(args.removed))
    print(json.dumps(result if args.command == "compare" else
                     {"captured": args.phase, "output": str(args.output)}, ensure_ascii=True))


if __name__ == "__main__":
    main()
