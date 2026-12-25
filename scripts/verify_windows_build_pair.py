"""Audit the two Check Windows artifacts against independently selected evidence.

Developer-only Python 3.10+; no extraction, network, or execution of binaries.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import struct
import zipfile

TARGET = "x86_64-pc-windows-msvc"
COMMAND = "cargo build --release --locked --bins"
BINARIES = ("NODES3D.exe", "nodes-cli.exe")
LIMIT = 256 * 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def hex_value(value, length):
    require(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{%d}" % length, value),
            f"expected {length} lowercase hexadecimal characters")
    return value


def sha(data):
    return hashlib.sha256(data).hexdigest()


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def member(z, name, limit=LIMIT):
    matches = [entry for entry in z.infolist() if entry.filename.casefold() == name.casefold()]
    require(len(matches) == 1 and matches[0].filename == name, f"missing/ambiguous member: {name}")
    entry = matches[0]
    require(not entry.is_dir() and not entry.flag_bits & 1 and entry.file_size <= limit,
            f"invalid member: {name}")
    with z.open(entry) as stream:
        data = stream.read(limit + 1)
    require(len(data) == entry.file_size and len(data) <= limit, f"size mismatch: {name}")
    return data


def pe_x64(data):
    require(len(data) >= 64 and data[:2] == b"MZ", "not a PE executable")
    offset = struct.unpack_from("<I", data, 60)[0]
    require(64 <= offset <= len(data) - 26 and data[offset:offset + 4] == b"PE\0\0"
            and struct.unpack_from("<H", data, offset + 4)[0] == 0x8664
            and struct.unpack_from("<H", data, offset + 24)[0] == 0x20B, "not PE32+ AMD64")


def authenticated_zip(path, digest):
    with Path(path).open("rb") as stream:
        data = stream.read(LIMIT + 1)
    require(len(data) <= LIMIT and sha(data) == hex_value(digest, 64),
            f"outer artifact too large or digest mismatch: {path}")
    return zipfile.ZipFile(io.BytesIO(data))


def audit(args):
    source = hex_value(args.source, 40)
    lock_blob = hex_value(args.lock_blob, 40)
    require(bool(args.version and args.rustc and args.cargo), "missing expected build metadata")
    expected = (args.built_exe, args.built_cli)
    require((args.audit_only and not any(expected)) or (not args.audit_only and all(expected)),
            "use --audit-only OR supply both independent pre-packaging binary digests")
    if not args.audit_only:
        expected = tuple(hex_value(value, 64) for value in expected)
    with authenticated_zip(args.packaged, args.packaged_digest) as outer, \
            authenticated_zip(args.expanded, args.expanded_digest) as expanded:
        require(set(outer.namelist()) == {"NODES3D-windows.zip", "NODES3D-windows.zip.sha256"},
                "unexpected outer package members")
        inner_bytes = member(outer, "NODES3D-windows.zip")
        inner_digest = sha(inner_bytes)
        sidecar = member(outer, "NODES3D-windows.zip.sha256", 1024).decode("ascii").splitlines()
        require(sidecar == [f"{inner_digest}  NODES3D-windows.zip"], "inner ZIP checksum mismatch")
        with zipfile.ZipFile(io.BytesIO(inner_bytes)) as inner:
            manifest = json.loads(member(inner, "BUILD-MANIFEST.json", 8 * 1024**2),
                                  object_pairs_hook=unique)
            fields = {"schema": 1, "product": "NODES", "channel": "development", "source_sha": source,
                      "target": TARGET, "version": args.version, "rustc": args.rustc, "cargo": args.cargo}
            for key, value in fields.items():
                require(type(manifest.get(key)) is type(value) and manifest[key] == value,
                        f"manifest {key} mismatch")
            result = {}
            lock_encoding = "exact"
            for name in (*BINARIES, "Cargo.lock", "BUILD-INFO.txt"):
                raw = member(inner, name)
                record = {"bytes": len(raw), "sha256": sha(raw)}
                require(manifest["files"].get(name) == record, f"manifest file mismatch: {name}")
                require(member(expanded, name) == raw, f"paired artifact mismatch: {name}")
                if name in BINARIES:
                    pe_x64(raw)
                    if not args.audit_only:
                        require(record["sha256"] == expected[BINARIES.index(name)],
                                f"independent build digest mismatch: {name}")
                elif name == "Cargo.lock":
                    blob = hashlib.sha1(f"blob {len(raw)}\0".encode() + raw).hexdigest()
                    if blob != lock_blob and args.allow_crlf_lock:
                        normalized = raw.replace(b"\r\n", b"\n")
                        require(raw == normalized.replace(b"\n", b"\r\n"), "mixed lock line endings")
                        blob = hashlib.sha1(f"blob {len(normalized)}\0".encode() + normalized).hexdigest()
                        lock_encoding = "CRLF-to-LF"
                    require(blob == lock_blob, "Cargo.lock Git blob mismatch")
                else:
                    lines = raw.decode("utf-8-sig").splitlines()
                    for key, value in (("Commit", source), ("Target", TARGET),
                                       ("Compiler", args.rustc), ("Build", COMMAND)):
                        matches = [line for line in lines if line.lstrip().casefold().startswith(key.casefold() + ":")]
                        require(matches == [f"{key}: {value}"], f"BUILD-INFO {key} mismatch or duplicate")
                result[name] = record
    return {"status": "PAIR_ONLY" if args.audit_only else "REFERENCE_MATCH", "source": source,
            "version": args.version, "target": TARGET, "build": COMMAND, "inner_sha256": inner_digest,
            "files": result, "lock_comparison": lock_encoding, "release_approved": False}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("packaged", "expanded", "packaged-digest", "expanded-digest", "source", "version",
                 "lock-blob", "rustc", "cargo"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--audit-only", action="store_true")
    p.add_argument("--allow-crlf-lock", action="store_true", help="allow only uniform CRLF checkout conversion")
    p.add_argument("--built-exe", help="trusted original build output SHA-256, not a package digest")
    p.add_argument("--built-cli", help="trusted original build output SHA-256, not a package digest")
    try:
        print(json.dumps(audit(p.parse_args()), indent=2, sort_keys=True))
    except (ValueError, KeyError, TypeError, AttributeError, OSError, zipfile.BadZipFile, RuntimeError) as error:
        p.exit(1, f"FAIL: {error}\n")


if __name__ == "__main__":
    main()
