#!/usr/bin/env python3
"""Actual NSIS install/uninstall with non-executable synthetic payloads.

Only run on fresh, GitHub-hosted Windows CI. Never invoke on a user PC.
No GUI, codecs or production binary are tested here.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))
import windows_distribution as distribution  # noqa: E402

SAMPLES = {
    "日本語 同名.morph": b"sample-A\x00\xff",
    "nested/longer.morph": b"short",
    "clean.morph": b"unchanged\x00\xff",
    "empty.morph": b"",
    "untouched-empty.morph": b"",
    "missing.morph": b"removed before uninstall",
}
EDITED = {
    "日本語 同名.morph": b"sample-B\x00\xff",
    "nested/longer.morph": b"longer user project",
    "empty.morph": b"\x00",
}


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


def digest(path):
    require(path.is_file(), f"Missing file: {path}")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def snapshot(paths):
    return {p: digest(p) for p in paths}


def unchanged(expected, stage):
    for path, before in expected.items():
        require(digest(path) == before, f"{stage}: user bytes changed: {path}")
    print(f"{stage}: preserved {len(expected)} file hashes", flush=True)


def absent(paths, stage):
    for path in paths:
        require(not path.exists(), f"{stage}: owned file remains: {path}")


def command(args, *, cwd=None, expected=0, timeout=120):
    p = subprocess.run(args, cwd=cwd, check=False, timeout=timeout)
    require(p.returncode == expected, f"Expected exit {expected}, got {p.returncode}: {args}")


def guard():
    if (sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("RUNNER_OS") != "Windows"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise RuntimeError("Refusing: only a disposable GitHub-hosted Windows runner is allowed")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
    require(re.fullmatch(r"[0-9a-f]{40}", source), "Invalid source SHA")
    require(source == os.environ.get("EXPECTED_SHA"), "Checkout SHA mismatch")
    local = Path(os.environ["LOCALAPPDATA"])
    require(local.is_absolute(), "Expected absolute local appdata")
    root, settings = local / "Programs/NODES", local / "NODES"
    projects = Path.home() / "Documents" / f"NODES-preservation-{source[:12]}"
    for path in (root, settings, projects):
        require(not path.exists() and not path.is_symlink(), f"Refusing existing user data: {path}")
    import winreg
    arp = r"Software\Microsoft\Windows\CurrentVersion\Uninstall"
    classes = r"Software\Classes"
    keys = [arp + r"\NODES", classes + r"\NODES.Project",
            classes + r"\07egta.NODES.Morph"]
    keys.extend(arp + rf"\07egta.NODES.{source[:12]}-test{i}" for i in (1, 2))
    access = winreg.KEY_READ | winreg.KEY_WOW64_64KEY
    for key in keys:
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, access):
                raise RuntimeError(f"Refusing existing installation registration: {key}")
        except FileNotFoundError:
            pass
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                            classes + r"\.morph\OpenWithProgids", 0, access) as key:
            for value in ("NODES.Project", "07egta.NODES.Morph"):
                try:
                    winreg.QueryValueEx(key, value)
                except FileNotFoundError:
                    continue
                raise RuntimeError(f"Refusing existing OpenWith registration: {value}")
    except FileNotFoundError:
        pass
    nsis = Path(os.environ["ProgramFiles(x86)"]) / "NSIS/makensis.exe"
    require(nsis.is_file(), "Preinstalled NSIS unavailable (no download)")
    print(f"Exact checkout: {source}; NSIS: {nsis}", flush=True)
    command([str(nsis), "/VERSION"])
    return source, root, settings, projects, nsis


def uninstall(directory, work):
    # Copy before running with _?= so exit status belongs to the actual
    # uninstaller, not the short-lived process that merely copies itself.
    copied = Path(tempfile.mkdtemp(dir=work)) / "Uninstall.exe"
    shutil.copyfile(directory / "Uninstall.exe", copied)
    command(f'"{copied}" /S _?={directory}', cwd=work)
    absent([directory / "NODES3D.exe", directory / "nodes-cli.exe",
            directory / "Uninstall.exe"], "uninstall")


def compile_legacy(nsis, work, version):
    folder = work / f"legacy-{version}"
    payload = folder / "payload"
    for name in ("NODES3D.exe", "nodes-cli.exe", "LICENSE-MIT", "LICENSE-APACHE",
                 "BUILD-INFO.txt", "README.md", "SHA256SUMS.txt",
                 "licenses/notice.txt", "docs/guide.txt"):
        write(payload / name, f"synthetic {name} version {version}".encode())
    for name, data in SAMPLES.items():
        write(payload / "examples" / name, data)
    if version == 2:
        write(payload / "examples/new.morph", b"new sample")
    script = folder / "NODES.nsi"
    shutil.copyfile(REPO / "packaging/windows/NODES.nsi", script)
    command([str(nsis), "/INPUTCHARSET", "UTF8", f"/DPAYLOAD={payload}", str(script)],
            cwd=folder)
    setup = folder / "NODES3D-Setup-x64.exe"
    require(setup.is_file(), "Legacy compiler output missing")
    return setup, payload


def legacy(nsis, work, root, outside):
    one, _ = compile_legacy(nsis, work, 1)
    two, payload = compile_legacy(nsis, work, 2)
    command([str(one), "/S"])
    examples = root / "distribution/examples"
    for name, data in SAMPLES.items():
        require((examples / name).read_bytes() == data, f"Initial sample missing: {name}")
    saved = [write(examples / name, data) for name, data in EDITED.items()]
    saved.extend([write(root / "利用者作品.morph", b"user root project"),
                  write(examples / "nested/自作.morphpart", b"user part")])
    # Leftovers of an install from before the rename to NODES3D.
    programs = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs"
    former = [write(root / "NODES.exe", b"former binary"), write(programs / "NODES.lnk", b"former shortcut")]
    expected = outside | snapshot(saved)
    command([str(two), "/S"])
    unchanged(expected, "legacy reinstall in place")
    absent(former, "former name after update")
    require((programs / "NODES3D.lnk").is_file(), "Start Menu shortcut missing")
    require(digest(root / "NODES3D.exe") == digest(payload / "NODES3D.exe"),
            "App binary did not update")
    require((examples / "new.morph").read_bytes() == b"new sample", "New sample missing")
    uninstall(root, work)
    unchanged(expected, "legacy uninstall")
    command([str(two), "/S"])
    unchanged(expected, "legacy reinstall after uninstall")
    uninstall(root, work)
    unchanged(expected, "legacy second uninstall")


def candidate_packages(nsis, work, source):
    synthetic = work / "synthetic-source"
    for name in ("README.md", "LICENSE-MIT", "LICENSE-APACHE", "Cargo.lock",
                 "docs/USER_GUIDE_JA.md", "docs/OFFLINE_MANUAL_JA.md", "docs/DEPENDENCIES.md",
                 "docs/WINDOWS_RUNTIME.md", "scripts/windows-portable-update.ps1",
                 "docs/development/DISTRIBUTION_CHANNELS_1039_1057_1058.md",
                 "licenses/notice.txt", "examples/interop/ai-vase.json"):
        write(synthetic / name, name.encode())
    write(synthetic / "Cargo.toml", b'[package]\nversion = "0.1.0"\n')
    metadata = write(work / "metadata.json", json.dumps({
        "packages": [{"name": "nodes", "id": "fixture", "targets": [{"name": "nodes-cli", "kind": ["bin"]}]}],
        "workspace_members": ["fixture"]}).encode())
    for name, data in SAMPLES.items():
        write(synthetic / "examples" / name, data)
    bins = work / "binaries"
    for name in ("NODES3D.exe", "nodes-cli.exe"):
        write(bins / name, distribution.synthetic_pe())
    original_root = distribution.ROOT
    setups = []
    try:
        distribution.ROOT = synthetic
        for i in (1, 2):
            build = f"{source[:12]}-test{i}"
            package = work / build
            distribution.prepare(bins, package, build, source, metadata)
            setup = package / f"NODES3D-{build}-Setup-x64.exe"
            command([str(nsis), "/INPUTCHARSET", "UTF8", f"/DBUILD_ID={build}",
                     f"/DPAYLOAD={package / 'payload'}", f"/DOUTPUT={setup}",
                     f"/DPAYLOAD_INCLUDE={package / 'payload.nsh'}",
                     str(REPO / "packaging/windows/NODES-candidate.nsi")], cwd=work)
            require(setup.is_file(), "Candidate compiler output missing")
            setups.append((build, setup))
    finally:
        distribution.ROOT = original_root
    return setups


def candidate(nsis, work, root, outside, source):
    (first_id, first_setup), (second_id, second_setup) = candidate_packages(nsis, work, source)
    first, second = root / first_id, root / second_id
    command([str(first_setup), "/S"])
    for name, data in SAMPLES.items():
        require((first / "examples" / name).read_bytes() == data, f"Initial sample missing: {name}")
    saved = [write(first / "examples" / name, data) for name, data in EDITED.items()]
    saved.extend([write(first / "利用者作品.morph", b"user root project"),
                  write(first / "examples/nested/自作.morphpart", b"user part")])
    (first / "examples/missing.morph").unlink()
    expected = outside | snapshot(saved)
    command([str(first_setup), "/S"], expected=2)
    unchanged(expected, "candidate duplicate refusal")
    command([str(second_setup), "/S"])
    unchanged(expected, "candidate side-by-side install")
    second_hash = digest(second / "NODES3D.exe")
    uninstall(first, work)
    absent([first / "examples/clean.morph", first / "examples/missing.morph",
            first / "examples/untouched-empty.morph", first / "MANIFEST.json"], "candidate remove unchanged payload")
    unchanged(expected, "candidate uninstall retains edited project")
    require(digest(second / "NODES3D.exe") == second_hash, "Other build changed")
    # An occupied slot must not be reused. This is a safe refusal, not a successful reinstall.
    command([str(first_setup), "/S"], expected=2)
    unchanged(expected, "candidate occupied-slot reinstall refusal")
    uninstall(second, work)
    require(not second.exists(), "Clean candidate slot was not removed")
    command([str(second_setup), "/S"])
    unchanged(expected, "candidate clean-slot reinstall")
    uninstall(second, work)
    require(not second.exists(), "Clean reinstalled slot was not removed")
    unchanged(expected, "candidate final uninstall")


def main():
    require(len(sys.argv) == 2 and sys.argv[1] in {"legacy", "candidate"},
            "Usage: run.py legacy|candidate")
    source, root, settings, projects, nsis = guard()
    outside = snapshot([
        write(settings / "settings.txt", b"settings sentinel"),
        write(settings / "favorites.json", b'{"fixture":true}'),
        write(settings / "recovery.morph", b"recovery sentinel"),
        write(projects / "作品 01.morph", b"external user project\x00\xff"),
        write(projects / "部品.morphpart", b"external user part"),
    ])
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as tmp:
        work = Path(tmp)
        if sys.argv[1] == "legacy":
            legacy(nsis, work, root, outside)
        else:
            candidate(nsis, work, root, outside, source)
    print(f"PASS {sys.argv[1]} project preservation at {source} (synthetic files only)", flush=True)


if __name__ == "__main__":
    main()
