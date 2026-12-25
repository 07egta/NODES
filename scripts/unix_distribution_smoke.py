#!/usr/bin/env python3
"""Independent, opt-in artifact consumer; Python 3.12+, no product dependency."""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import time
import zipfile
from pathlib import Path, PurePosixPath

TARGETS = {
    'linux-x64': ('Linux', 'x86_64', 'x86_64-unknown-linux-gnu', 'linux'),
    'macos-arm64': ('Darwin', 'arm64', 'aarch64-apple-darwin', 'macos'),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def command(argv, cwd=None, env=None):
    started = time.monotonic()
    result = subprocess.run(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, timeout=60, check=False)
    require(result.returncode == 0, f'{argv}: exit {result.returncode}: {result.stderr[-2000:]!r}')
    return result.stdout.decode('utf-8'), round((time.monotonic() - started) * 1000, 2)


def version(value):
    return f'{value >> 16}.{(value >> 8) & 255}.{value & 255}'


def inspect_binary(path, target):
    with path.open('rb') as stream:
        header = stream.read(64)
        if target == 'linux-x64':
            require(header[:6] == b'\x7fELF\x02\x01' and len(header) == 64, 'not ELF64 LE')
            require(struct.unpack_from('<H', header, 18)[0] == 62, 'not ELF x86-64')
            require(struct.unpack_from('<H', header, 16)[0] in (2, 3), 'not ELF executable/PIE')
            result = {'format': 'ELF64 x86-64'}
            if shutil.which('readelf'):
                dynamic, _ = command(['readelf', '-dW', str(path)])
                versions, _ = command(['readelf', '-VW', str(path)])
                result['needed'] = re.findall(r'\(NEEDED\).*?\[(.*?)\]', dynamic)
                result['rpath_runpath'] = re.findall(r'\((?:RPATH|RUNPATH)\).*?\[(.*?)\]', dynamic)
                glibc = set(re.findall(r'\bGLIBC_([0-9]+(?:\.[0-9]+)+)\b', versions))
                result['max_glibc_symbol'] = max(glibc, key=lambda v: tuple(map(int, v.split('.'))), default=None)
            return result
        require(header[:4] == b'\xcf\xfa\xed\xfe', 'not thin Mach-O 64 LE')
        _, cpu, _, kind, count, size, _, _ = struct.unpack_from('<8I', header)
        require(cpu == 0x0100000c and kind == 2, 'not arm64 Mach-O executable')
        require(size <= 16 * 1024 * 1024 and count <= size // 8, 'invalid load command count/size')
        stream.seek(32)
        data = stream.read(size)
        require(len(data) == size, 'truncated load commands')
        pos = 0
        result = {'format': 'Mach-O arm64', 'needed': [], 'rpath_runpath': [], 'code_signature_command': False}
        for _ in range(count):
            require(pos + 8 <= size, 'truncated command header')
            cmd, length = struct.unpack_from('<II', data, pos)
            require(length >= 8 and length % 8 == 0 and pos + length <= size, 'invalid load command')
            item = data[pos:pos + length]
            if cmd in (0xc, 0x80000018, 0x8000001f, 0x20, 0x80000023, 0x8000001c):
                require(length >= 12, 'truncated dylib/rpath')
                offset = struct.unpack_from('<I', item, 8)[0]
                require((12 if cmd == 0x8000001c else 24) <= offset < length and b'\0' in item[offset:], 'invalid dylib/rpath offset')
                key = 'rpath_runpath' if cmd == 0x8000001c else 'needed'
                result[key].append(item[offset:].split(b'\0', 1)[0].decode('utf-8'))
            elif cmd == 0x32:
                require(length >= 24, 'truncated build version')
                system, minimum, sdk = struct.unpack_from('<III', item, 8)
                require(system == 1, 'not macOS')
                result.update(minimum_macos=version(minimum), sdk=version(sdk))
            elif cmd == 0x24:
                require(length >= 16, 'truncated minimum version')
                minimum, sdk = struct.unpack_from('<II', item, 8)
                result.update(minimum_macos=version(minimum), sdk=version(sdk))
            elif cmd == 0x1d:
                result['code_signature_command'] = True
            pos += length
        require(pos == size, 'load command size mismatch')
        return result


def audit(args, root):
    system, machine, triple, short = TARGETS[args.target]
    require(sha(args.artifact) == args.zip_sha, 'outer Actions ZIP SHA256 mismatch')
    archive_name = f'NODES3D-{args.target}.tar.gz'
    package = root / 'NODES package \u65e5\u672c'
    package.mkdir()
    archive = root / archive_name
    with zipfile.ZipFile(args.artifact) as outer:
        names = outer.namelist()
        require(len(names) == len(set(names)), 'duplicate ZIP member')
        require(outer.getinfo(archive_name).file_size <= 512 * 1024 * 1024, 'archive too large')
        with outer.open(archive_name) as source, archive.open('wb') as destination:
            shutil.copyfileobj(source, destination)
        checksum = outer.read(archive_name + '.sha256').decode().split()
        require(checksum == [sha(archive), archive_name], 'inner tar SHA256/name mismatch')
        evidence = json.loads(outer.read(f'nodes-{short}-smoke.json'))
        dependencies = outer.read(f'nodes-{short}-dependencies.txt').decode()
        signatures = outer.read('nodes-macos-signatures.txt').decode() if short == 'macos' else None
    expected_names = ['NODES3D', 'nodes-cli'] + (['nodes-agent'] if args.agent == 'yes' else [])
    require(evidence['platform'] == system and evidence['architecture'] == machine, 'CI platform mismatch')
    require(evidence['agent_expected'] is (args.agent == 'yes'), 'CI agent expectation mismatch')
    require(set(evidence['files']) == set(expected_names), 'CI binary inventory mismatch')
    with tarfile.open(archive, 'r:gz') as tar:
        members = tar.getmembers()
        require(len(members) <= 10000 and sum(m.size for m in members) <= 1024**3, 'tar limits exceeded')
        seen = set()
        binaries = {}
        for member in members:
            name = PurePosixPath(member.name)
            require(not name.is_absolute() and '..' not in name.parts and '\\' not in member.name, 'unsafe tar path')
            require((member.isfile() or member.isdir()) and name not in seen, 'unsafe or duplicate tar member')
            seen.add(name)
            if str(name) in ('NODES3D', 'nodes-cli', 'nodes-agent'):
                require(member.isfile() and member.mode & stat.S_IXUSR, f'{name}: missing owner execute bit')
                binaries[str(name)] = oct(member.mode)
        require(set(binaries) == set(expected_names), 'archive binary inventory mismatch')
        tar.extractall(package, members=members, filter='data')
    info = (package / 'BUILD-INFO.txt').read_text().splitlines()
    require(f'Commit: {args.commit}' in info and f'Target: {triple}' in info, 'BUILD-INFO SHA/target mismatch')
    report = {'target': triple, 'commit': args.commit, 'outer_sha256': args.zip_sha,
              'tar_sha256': checksum[0], 'host': platform.platform(), 'agent_expected': args.agent == 'yes',
              'native_requested': args.native, 'gui_interactive': 'not tested', 'physical_hardware': 'not tested',
              'notarization': 'not verified', 'bit_reproducible_build': 'not tested',
              'ci_dependencies': dependencies, 'ci_codesign': signatures, 'binaries': {}}
    for name in expected_names:
        binary = package / name
        require(binary.is_file() and not binary.is_symlink() and os.access(binary, os.X_OK), f'{name}: not executable after extract')
        recorded = evidence['files'][name]
        require(sha(binary) == recorded['sha256'] and binary.stat().st_size == recorded['bytes'], f'{name}: CI hash/size mismatch')
        result = inspect_binary(binary, args.target)
        result.update(mode=binaries[name], sha256=recorded['sha256'], bytes=recorded['bytes'])
        report['binaries'][name] = result
        if short == 'macos':
            require(all(dep.startswith(('/usr/lib/', '/System/Library/')) for dep in result['needed']), f'{name}: non-system dylib; review required')
            require(not result['rpath_runpath'], f'{name}: unexpected rpath; review required')
            require(all(dep in dependencies for dep in result['needed']), f'{name}: dependency missing in CI evidence')
    if not args.native:
        return report
    require((platform.system(), platform.machine()) == (system, machine), 'native host architecture mismatch')
    cwd = root / 'unrelated cwd \u691c\u8a3c'
    home = root / 'isolated home'
    cwd.mkdir()
    home.mkdir()
    env = {'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'HOME': str(home), 'LANG': 'C.UTF-8' if short == 'linux' else 'en_US.UTF-8', 'TMPDIR': str(root)}
    for name in expected_names:
        binary = package / name
        if short == 'linux':
            require('needed' in report['binaries'][name], 'readelf required for Linux native test')
            output, _ = command(['ldd', str(binary)], cwd, env)
            require('not found' not in output, f'{name}: unresolved dependency')
            report['binaries'][name]['native_ldd'] = output
        else:
            output, _ = command(['otool', '-L', str(binary)], cwd, env)
            report['binaries'][name]['native_otool'] = output
            sig = subprocess.run(['codesign', '--verify', '--strict', str(binary)], cwd=cwd, env=env, capture_output=True, timeout=60)
            identity = subprocess.run(['codesign', '-dv', '--verbose=4', str(binary)], cwd=cwd, env=env, capture_output=True, timeout=60)
            report['binaries'][name].update(codesign_exit=sig.returncode, codesign_identity=identity.stderr.decode(errors='replace'))
    gui, gui_ms = command([os.path.relpath(package / 'NODES3D', cwd), '--node-catalog'], cwd, env)
    cli, cli_ms = command([os.path.relpath(package / 'nodes-cli', cwd), 'catalog'], cwd, env)
    gui, cli = json.loads(gui), json.loads(cli)
    require(bool(gui) and isinstance(cli, dict) and cli.get('ok') is True and gui == cli.get('result', {}).get('catalog'), 'GUI/CLI catalog mismatch')
    report['native_catalog'] = {'status': 'pass', 'gui_ms': gui_ms, 'cli_ms': cli_ms, 'relative_paths': True, 'isolated_home': True}
    if args.agent == 'yes':
        output, ms = command([os.path.relpath(package / 'nodes-agent', cwd), '--empty'], cwd, env)
        require(not output.strip(), 'unexpected agent stdout on EOF')
        report['agent_eof'] = {'status': 'pass', 'ms': ms, 'mcp_protocol': 'not tested by this script'}
    else:
        report['agent_eof'] = {'status': 'not integrated; not tested'}
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('artifact', type=Path)
    parser.add_argument('--target', choices=TARGETS, required=True)
    parser.add_argument('--commit', required=True)
    parser.add_argument('--zip-sha', required=True, help='independently obtained Actions artifact SHA256')
    parser.add_argument('--agent', choices=('yes', 'no'), required=True, help='expected from source, not artifact')
    parser.add_argument('--native', action='store_true', help='execute only trusted artifacts on matching OS/arch')
    parser.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    require(re.fullmatch('[0-9a-f]{40}', args.commit), 'invalid commit SHA')
    require(re.fullmatch('[0-9a-f]{64}', args.zip_sha), 'invalid ZIP SHA256')
    with tempfile.TemporaryDirectory(prefix='nodes-unix-smoke-') as directory:
        report = audit(args, Path(directory))
    args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
