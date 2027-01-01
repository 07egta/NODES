#!/usr/bin/env python3
"""Build-only, stdlib Windows x64 candidate packaging. No user runtime dependency."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path, PurePosixPath
import re
import struct
import tempfile
import tomllib
import zipfile

from packaged_smoke import agent_target

ROOT = Path(__file__).resolve().parents[1]
LOGO = ROOT / "assets/logo/nodes-app-icon.svg"
MAX_FILE = 256 * 1024 * 1024
CRT = re.compile(r"^(?:vcruntime|msvcp|msvcr\d|concrt|vcomp).*\.dll$", re.I)
BUILD_ID = re.compile(r"[0-9a-f]{12}(?:-test[12])?")
RESERVED = {"CON", "PRN", "AUX", "NUL", *(f"COM{i}" for i in range(1, 10)),
            *(f"LPT{i}" for i in range(1, 10)),
            *(f"{prefix}{i}" for prefix in ("COM", "LPT") for i in "¹²³")}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def safe_relative(name):
    parts = name.split("/")
    require(all(p and p not in {".", ".."} and p[-1] not in " ."
                and not any(c in p for c in '\\/:*?"<>|$\x00')
                and not any(ord(c) < 32 for c in p)
                and p.split(".")[0].upper() not in RESERVED for p in parts),
            f"unsafe Windows payload path: {name!r}")
    return PurePosixPath(name)


def read_file(path):
    require(path.is_file() and not path.is_symlink(), f"not a regular file: {path}")
    require(path.stat().st_size <= MAX_FILE, f"oversized file: {path}")
    with path.open("rb") as stream:
        data = stream.read(MAX_FILE + 1)
    require(len(data) <= MAX_FILE, f"oversized file: {path}")
    return data


def pe_imports(data):
    """Inspect direct and delay-load imports; fail closed on malformed PE32+ x64."""
    def unpack(fmt, offset):
        require(0 <= offset <= len(data) - struct.calcsize(fmt), "truncated PE")
        return struct.unpack_from(fmt, data, offset)

    require(data[:2] == b"MZ", "missing DOS signature")
    pe, = unpack("<I", 0x3c)
    require(data[pe:pe + 4] == b"PE\0\0", "missing PE signature")
    machine, sections = unpack("<HH", pe + 4)
    optional_size, = unpack("<H", pe + 20)
    opt = pe + 24
    require(machine == 0x8664 and 0 < sections <= 96, "expected x64 PE")
    require(optional_size >= 112 and unpack("<H", opt)[0] == 0x20b, "expected PE32+")
    number, = unpack("<I", opt + 108)
    require(number <= (optional_size - 112) // 8, "invalid directory count")
    section_table = opt + optional_size
    ranges = []
    for i in range(sections):
        size, address, raw_size, raw = unpack("<IIII", section_table + 40*i + 8)
        require(raw <= len(data) and raw_size <= len(data) - raw, "bad PE section")
        ranges.append((address, max(size, raw_size), raw, raw_size))

    def locate(rva, size):
        hits = [(raw + rva - addr, raw_size - (rva - addr))
                for addr, span, raw, raw_size in ranges
                if addr <= rva < addr + span and rva - addr + size <= raw_size]
        require(len(hits) == 1, "unmapped or ambiguous import RVA")
        return hits[0]

    def name_at(rva):
        offset, available = locate(rva, 1)
        end = data.find(b"\0", offset, offset + min(available, 260))
        require(end > offset, "unterminated DLL name")
        name = data[offset:end].decode("ascii").lower()
        require(re.fullmatch(r"[a-z0-9_.-]+\.dll", name) is not None, "invalid DLL name")
        return name

    def directory(index, stride, name_index):
        if number <= index:
            return []
        rva, size = unpack("<II", opt + 112 + 8*index)
        if rva == size == 0:
            return []
        require(rva != 0 and stride <= size <= 1024*1024, "bad import directory")
        offset, _ = locate(rva, size)
        names = []
        for pos in range(offset, offset + size - stride + 1, stride):
            fields = unpack("<" + "I" * (stride // 4), pos)
            if not any(fields):
                return sorted(set(names))
            if index == 13:
                require(fields[0] == 1, "unsupported VA delay-import descriptor")
            names.append(name_at(fields[name_index]))
        raise ValueError("unterminated import directory")

    return {"direct": directory(1, 20, 3), "delay": directory(13, 32, 1)}


def icon_bytes():
    # assets/logo/nodes-app-icon.svg (one rounded tile, closed M/C paths), drawn from
    # distances as a 32-bit ICO DIB.
    def outline(data):
        start, *curves = data.rstrip("Z").split("C")
        points = [tuple(map(float, start[1:].split()))]
        for curve in curves:
            v = list(map(float, curve.split()))
            p = [points[-1], *zip(v[::2], v[1::2])]
            for t in (i/16 for i in range(1, 17)):
                weights = (1 - t)**3, 3*(1 - t)**2*t, 3*(1 - t)*t*t, t**3
                points.append(tuple(sum(w*q[i] for w, q in zip(weights, p)) for i in (0, 1)))
        return list(zip(points, points[1:] + points[:1]))

    def signed(x, y, edges):
        inside, nearest = False, math.inf
        for (ax, ay), (bx, by) in edges:
            dx, dy = bx - ax, by - ay
            if (ay > y) != (by > y) and x < dx*(y - ay)/dy + ax:
                inside = not inside
            t = max(0, min(1, ((x - ax)*dx + (y - ay)*dy) / ((dx*dx + dy*dy) or 1)))
            nearest = min(nearest, math.hypot(x - ax - t*dx, y - ay - t*dy))
        return -nearest if inside else nearest

    svg = LOGO.read_text(encoding="utf-8")
    shapes = [outline(data) for data in re.findall(r'<path d="([^"]+)"', svg)]
    require(len(shapes) == 3, "unexpected logo shapes")
    pixels = bytearray()
    for y in reversed(range(64)):
        for x in range(64):
            px, py = x + 0.5, y + 0.5
            qx, qy = abs(px - 32) - 18, abs(py - 32) - 18
            tile = math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - 14
            distance = min(signed(px, py, edges) for edges in shapes)
            white = round(255*max(0, min(1, 0.5 - distance)))
            pixels.extend((white, white, white, round(255*max(0, min(1, 0.5 - tile)))))
    mask = bytes(64*8)
    dib = struct.pack("<IiiHHIIiiII", 40, 64, 128, 1, 32, 0, len(pixels),
                      0, 0, 0, 0) + pixels + mask
    return (struct.pack("<HHH", 0, 1, 1) +
            struct.pack("<BBBBHHII", 64, 64, 0, 0, 1, 32, len(dib), 22) + dib)


def prepare(binaries, output, build_id, source, metadata, channel="development", require_agent=False):
    require(BUILD_ID.fullmatch(build_id) is not None, "invalid build ID")
    require(re.fullmatch(r"[0-9a-f]{40}", source) is not None
            and build_id.startswith(source[:12]), "invalid source SHA")
    require(channel in {"development", "stable"}, "invalid release channel")
    require(channel != "stable" or build_id == source[:12], "test builds cannot be stable")
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["package"]["version"]
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?", version)
            is not None, "invalid Cargo version")
    require(channel != "stable" or re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version)
            is not None, "stable requires a non-prerelease version")
    # Cargo metadata, not source-file layout or a cached binary, is authoritative.
    agent = agent_target(metadata)
    require(not require_agent or agent, "required agent target absent from Cargo metadata")
    require(channel != "stable" or agent, "stable requires integrated agent target")
    executable_names = ("NODES.exe", "nodes-cli.exe") + (("nodes-agent.exe",) if agent else ())
    for name in executable_names:
        require((binaries / name).is_file(), f"missing required build output: {name}")
    output.mkdir(parents=False, exist_ok=False)
    payload = output / "payload"
    payload.mkdir()
    seen = set()

    def add(name, data):
        rel = safe_relative(name)
        require(name.casefold() not in seen, f"case-insensitive duplicate: {name}")
        seen.add(name.casefold())
        dest = payload.joinpath(*rel.parts)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)

    imports = {}
    for name in executable_names:
        raw = read_file(binaries / name)
        imports[name] = pe_imports(raw)
        external = [dll for kind in imports[name].values() for dll in kind if CRT.match(dll)]
        require(not external, f"{name}: external MSVC runtime imports: {external}")
        add(name, raw)
    for name in ("README.md", "LICENSE-MIT", "LICENSE-APACHE", "Cargo.lock",
                 "docs/USER_GUIDE_JA.md", "docs/OFFLINE_MANUAL_JA.md", "docs/DEPENDENCIES.md",
                 "docs/WINDOWS_RUNTIME.md", "examples/interop/ai-vase.json",
                 "scripts/windows-portable-update.ps1",
                 "docs/development/DISTRIBUTION_CHANNELS_1039_1057_1058.md"):
        add(name, read_file(ROOT / name))
    for folder in ("licenses", "examples"):
        for path in sorted((ROOT / folder).rglob("*")):
            require(not path.is_symlink(), f"symlink not allowed: {path}")
            if path.is_file() and (folder == "licenses" or path.suffix == ".morph"):
                add(path.relative_to(ROOT).as_posix(), read_file(path))
    add("NODES.ico", icon_bytes())
    add("BUILD-INFO.txt", (
        f"NODES Windows x64 {channel} candidate\nSource: {source}\nBuild: {build_id}\n"
        f"Version: {version}\nAgent: {'included' if agent else 'not integrated'}\n"
        "Expected: static MSVC CRT; PE imports inspected. Dynamic loading not proven.\n"
        "Unsigned unless verified independently. Clean Windows GUI and hardware unverified.\n"
        "User data is outside the installed build directory. Do not extract over projects.\n"
        "docs/WINDOWS_RUNTIME.md describes the historical dynamic CRT package.\n"
    ).encode())
    records = [{"path": p.relative_to(payload).as_posix(),
                "bytes": p.stat().st_size, "sha256": hashlib.sha256(read_file(p)).hexdigest()}
               for p in sorted(payload.rglob("*")) if p.is_file()]
    add("MANIFEST.json", (json.dumps({"schema": 2, "source": source, "build_id": build_id,
                                     "version": version, "channel": channel,
                                     "target": "x86_64-pc-windows-msvc", "agent_available": agent,
                                     "pe_imports": imports, "files": records},
                                    indent=2, ensure_ascii=False) + "\n").encode())

    names = sorted(p.relative_to(payload).as_posix() for p in payload.rglob("*") if p.is_file())
    # File paths are controlled by safe_relative. NSIS needs Windows path separators.
    parents = set()
    for name in names:
        parents.update(str(p) for p in PurePosixPath(name).parents if str(p) != ".")
    install = ["!macro InstallPayload"]
    uninstall = ["!macro RemovePayload"]
    for name in names:
        p = PurePosixPath(name)
        parent = str(p.parent).replace("/", "\\")
        dest = "$INSTDIR" if parent == "." else "$INSTDIR\\" + parent
        win_name = name.replace("/", "\\")
        install.extend([f'  SetOutPath "{dest}"', '  IfErrors failed',
                        f'  File "${{PAYLOAD}}\\{win_name}"', '  IfErrors failed'])
        # A shipped project can be edited by the user. Embed the pristine bytes
        # in the uninstaller; compare before deleting, not by time or filename.
        if p.parts[0] == "examples" and p.suffix == ".morph":
            tag = len(uninstall)
            preserve = f"preserve_example_{tag}"
            done = f"example_done_{tag}"
            uninstall.extend([
                f'  IfFileExists "$INSTDIR\\{win_name}" 0 {done}',
                '  ClearErrors',
                f'  File "/oname=$PLUGINSDIR\\original-example.morph" "${{PAYLOAD}}\\{win_name}"',
                f'  IfErrors {preserve}',
                f'  Push "$INSTDIR\\{win_name}"',
                '  Call un.RemoveUnchangedExample',
                '  IfErrors busy',
                f'  Goto {done}',
                f'  {preserve}:',
                f'  DetailPrint "Preserving user project: $INSTDIR\\{win_name}"',
                '  ClearErrors',
                f'  {done}:',
            ])
        else:
            # Ignore missing files after a failed partial install, not locks.
            uninstall.extend([f'  IfFileExists "$INSTDIR\\{win_name}" 0 +3',
                              f'  Delete "$INSTDIR\\{win_name}"', '  IfErrors busy'])
    uninstall.extend(f'  RMDir "$INSTDIR\\{p.replace("/", chr(92))}"'
                     for p in sorted(parents, key=lambda p: (-p.count("/"), p)))
    # Nonempty directories may contain user files; leave them and clear RMDir errors.
    uninstall.extend(["  ClearErrors", "!macroend"])
    (output / "payload.nsh").write_text(
        "\n".join(install + ["!macroend"] + uninstall) + "\n", encoding="utf-8-sig")
    archive = output / f"NODES-{build_id}-Windows-x64.zip"
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name in names:
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            z.writestr(info, read_file(payload.joinpath(*PurePosixPath(name).parts)))
    with zipfile.ZipFile(archive) as z:
        require(z.namelist() == names and z.testzip() is None, "ZIP integrity failure")
        for name in names:
            require(z.read(name) == read_file(payload.joinpath(*PurePosixPath(name).parts)),
                    f"ZIP content mismatch: {name}")
    print(json.dumps({"archive": str(archive), "sha256": hashlib.sha256(read_file(archive)).hexdigest(),
                      "files": len(names), "imports": imports}, indent=2))


def synthetic_pe(direct=b"KERNEL32.dll", delayed=b"USER32.dll"):
    """A minimal byte-level fixture, not an executable or compiler output."""
    data = bytearray(0x800)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3c, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HH", data, 0x84, 0x8664, 1)
    struct.pack_into("<H", data, 0x94, 240)
    opt = 0x98
    struct.pack_into("<H", data, opt, 0x20b)
    struct.pack_into("<I", data, opt + 108, 16)
    struct.pack_into("<II", data, opt + 112 + 8, 0x1000, 40)
    struct.pack_into("<II", data, opt + 112 + 8*13, 0x1040, 64)
    struct.pack_into("<IIII", data, opt + 240 + 8, 0x600, 0x1000, 0x600, 0x200)
    struct.pack_into("<IIIII", data, 0x200, 0, 0, 0, 0x1100, 0x1200)
    struct.pack_into("<IIIIIIII", data, 0x240, 1, 0x1140, 0, 0, 0, 0, 0, 0)
    data[0x300:0x300 + len(direct) + 1] = direct + b"\0"
    data[0x340:0x340 + len(delayed) + 1] = delayed + b"\0"
    return bytes(data)


def packaging_fixture():
    global ROOT
    previous = ROOT
    try:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ROOT = root / "source"
            files = ("README.md", "LICENSE-MIT", "LICENSE-APACHE", "Cargo.lock",
                     "docs/USER_GUIDE_JA.md", "docs/OFFLINE_MANUAL_JA.md", "docs/DEPENDENCIES.md",
                     "docs/WINDOWS_RUNTIME.md", "examples/interop/ai-vase.json",
                     "scripts/windows-portable-update.ps1",
                     "docs/development/DISTRIBUTION_CHANNELS_1039_1057_1058.md",
                     "licenses/example.txt", "examples/日本語.morph")
            for name in files:
                path = ROOT / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(name.encode())
            (ROOT / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
            bins = root / "binaries"
            bins.mkdir()
            for name in ("NODES.exe", "nodes-cli.exe"):
                (bins / name).write_bytes(synthetic_pe())
            metadata = root / "metadata.json"
            package = {"name": "nodes", "id": "fixture", "targets": [
                {"name": "nodes-cli", "kind": ["bin"]}]}

            def write_metadata():
                metadata.write_text(json.dumps({"packages": [package],
                                                "workspace_members": ["fixture"]}), encoding="utf-8")

            write_metadata()
            source = "0" * 40
            a, b = root / "first", root / "second"
            prepare(bins, a, source[:12], source, metadata)
            prepare(bins, b, source[:12], source, metadata)
            archive = f"NODES-{source[:12]}-Windows-x64.zip"
            assert (a / archive).read_bytes() == (b / archive).read_bytes()
            with zipfile.ZipFile(a / archive) as z:
                records = json.loads(z.read("MANIFEST.json"))["files"]
                assert {x["path"] for x in records} | {"MANIFEST.json"} == set(z.namelist())
                for entry in records:
                    assert hashlib.sha256(z.read(entry["path"])).hexdigest() == entry["sha256"]
            include = (a / "payload.nsh").read_text(encoding="utf-8-sig")
            assert "docs/OFFLINE_MANUAL_JA.md" in {x["path"] for x in records}
            with zipfile.ZipFile(a / archive) as z:
                assert z.read("docs/OFFLINE_MANUAL_JA.md") == b"docs/OFFLINE_MANUAL_JA.md"
            assert 'File "${PAYLOAD}\\examples\\日本語.morph"' in include
            assert 'Push "$INSTDIR\\examples\\日本語.morph"' in include
            assert 'Call un.RemoveUnchangedExample' in include
            assert 'Delete "$INSTDIR\\examples\\日本語.morph"' not in include
            assert 'Delete "$INSTDIR\\NODES.exe"' in include
            assert "RMDir /r" not in include
            # Missing integrated agent must fail, stale binaries must not be included.
            (bins / "nodes-agent.exe").write_bytes(synthetic_pe())
            prepare(bins, root / "stale", source[:12], source, metadata)
            assert not (root / "stale/payload/nodes-agent.exe").exists()
            try:
                prepare(bins, root / "required", source[:12], source, metadata, require_agent=True)
            except ValueError as error:
                assert "required agent target absent" in str(error)
            else:
                raise AssertionError("cached executable satisfied absent Cargo target")
            try:
                prepare(bins, root / "stale-stable", source[:12], source, metadata, "stable")
            except ValueError as error:
                assert "stable requires integrated agent target" in str(error)
            else:
                raise AssertionError("stable accepted stale agent")
            # Explicit custom bin path: no src/bin/nodes-agent.rs file is present.
            package["targets"].append({"name": "nodes-agent", "kind": ["bin"],
                                       "src_path": str(ROOT / "custom-agent.rs")})
            write_metadata()
            try:
                (bins / "nodes-agent.exe").unlink()
                prepare(bins, root / "missing", source[:12], source, metadata, "stable")
            except ValueError as error:
                assert "missing required build output: nodes-agent.exe" in str(error)
            else:
                raise AssertionError("stable accepted missing agent")
            (bins / "nodes-agent.exe").write_bytes(synthetic_pe())
            prepare(bins, root / "agent", source[:12], source, metadata)
            manifest = json.loads((root / "agent/payload/MANIFEST.json").read_bytes())
            assert manifest["agent_available"] is True
            assert "nodes-agent.exe" in {x["path"] for x in manifest["files"]}
            assert "nodes-agent.exe" in (root / "agent/payload.nsh").read_text(encoding="utf-8-sig")
            prepare(bins, root / "stable", source[:12], source, metadata, "stable")
            assert json.loads((root / "stable/payload/MANIFEST.json").read_bytes())["channel"] == "stable"
            # Both direct and delay imports must cause rejection before archive output.
            for i, raw in enumerate((synthetic_pe(direct=b"VCRUNTIME140.dll"),
                                     synthetic_pe(delayed=b"MSVCP140.dll"))):
                (bins / "NODES.exe").write_bytes(raw)
                try:
                    prepare(bins, root / f"bad{i}", source[:12], source, metadata)
                except ValueError as error:
                    assert "external MSVC runtime" in str(error)
                else:
                    raise AssertionError("accepted external CRT")
    finally:
        ROOT = previous


def self_test():
    # Path rejection and malformed PE tests are independent of Windows tools.
    for name in ("../escape", "x/../y", "x\\y", "CON.txt", "a/aux", "x$", "x.", "a//b"):
        try:
            safe_relative(name)
        except ValueError:
            pass
        else:
            raise AssertionError(f"accepted unsafe path: {name}")
    assert str(safe_relative("examples/日本語.morph")) == "examples/日本語.morph"
    for data in (b"", b"MZ", b"MZ" + bytes(1024)):
        try:
            pe_imports(data)
        except ValueError:
            pass
        else:
            raise AssertionError("accepted malformed PE")
    assert pe_imports(synthetic_pe()) == {"direct": ["kernel32.dll"], "delay": ["user32.dll"]}
    invalid = bytearray(synthetic_pe())
    struct.pack_into("<I", invalid, 0x240, 0)
    try:
        pe_imports(bytes(invalid))
    except ValueError:
        pass
    else:
        raise AssertionError("accepted legacy delay-import descriptor")
    packaging_fixture()
    icon = icon_bytes()
    assert struct.unpack_from("<HHH", icon) == (0, 1, 1)
    length, offset = struct.unpack_from("<II", icon, 14)
    assert offset + length == len(icon)
    assert CRT.match("VCRUNTIME140_1.dll") and not CRT.match("kernel32.dll")
    print("Windows packaging self-test passed (path/positive and malformed PE/ZIP/manifest/icon/CRT policy)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--binaries", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--build-id")
    parser.add_argument("--source")
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--channel", choices=("development", "stable"), default="development")
    parser.add_argument("--require-agent", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    else:
        if not all((args.binaries, args.output, args.build_id, args.source, args.metadata)):
            parser.error("packaging requires --binaries --output --build-id --source --metadata")
        prepare(args.binaries, args.output, args.build_id, args.source, args.metadata,
                args.channel, args.require_agent)


if __name__ == "__main__":
    main()
