#!/usr/bin/env python3
"""Independent QA for existing NODES candidate artifacts; no build or install on Linux."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import tempfile
import time
import zipfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def names(z):
    seen = set()
    for item in z.infolist():
        name = item.filename
        parts = name.split('/')
        require(not item.is_dir() and all(p and p not in ('.', '..') and
                not p.endswith((' ', '.')) and not re.search(r'[<>:"\\|?*\x00-\x1f]', p)
                and not re.fullmatch(r'(?i:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])', p.split('.')[0])
                for p in parts), 'unsafe path: ' + name)
        require(not stat.S_ISLNK(item.external_attr >> 16), 'symlink: ' + name)
        require(name.casefold() not in seen, 'duplicate path: ' + name)
        seen.add(name.casefold())
    require(not any('/'.join(n.split('/')[:i]) in seen for n in seen
                    for i in range(1, len(n.split('/')))), 'file/directory collision')
    return set(z.namelist())


def read_json(z, name):
    return json.loads(z.read(name).decode('utf-8-sig'))


def brand(manifest):
    # Artifacts from before the December 2026 rename are NODES, later ones NODES3D.
    return 'NODES3D' if any(e['path'] == 'NODES3D.exe' for e in manifest['files']) else 'NODES'


def audit(path, source, digest):
    raw = Path(path).read_bytes()
    require(re.fullmatch(r'[0-9a-f]{40}', source) and sha(raw) == digest, 'source format or outer digest mismatch')
    with zipfile.ZipFile(io.BytesIO(raw)) as outer:
        files = names(outer)
        require(outer.testzip() is None, 'outer CRC failure')
        manifest = read_json(outer, 'MANIFEST.json')
        require(manifest['schema'] == 2 and manifest['source'] == source and
                manifest['target'] == 'x86_64-pc-windows-msvc', 'wrong manifest identity')
        build = manifest['build_id']
        require(build == source[:12], 'not a published candidate build ID')
        name = brand(manifest)
        setup, archive = f'{name}-{build}-Setup-x64.exe', f'{name}-{build}-Windows-x64.zip'
        sums = {}
        for line in outer.read('SHA256SUMS.txt').decode('ascii').splitlines():
            h, n = line.split('  ', 1)
            require(n not in sums and re.fullmatch(r'[0-9a-f]{64}', h), 'bad checksum record')
            sums[n] = h
        require(set(sums) == {n for n in files if '/' not in n and n != 'SHA256SUMS.txt'}, 'checksum coverage')
        for n, h in sums.items():
            require(sha(outer.read(n)) == h, 'outer member hash: ' + n)
        payload = outer.read(archive)
        with zipfile.ZipFile(io.BytesIO(payload)) as inner:
            actual = names(inner)
            require(inner.read('MANIFEST.json') == outer.read('MANIFEST.json'), 'manifest mismatch')
            records = {e['path']: e for e in manifest['files']}
            require(len(records) == len(manifest['files']) and set(records) | {'MANIFEST.json'} == actual
                    and 'MANIFEST.json' not in records, 'manifest coverage')
            for n, e in records.items():
                data = inner.read(n)
                require(len(data) == e['bytes'] and sha(data) == e['sha256'], 'payload mismatch: ' + n)
            exes = {f'{name}.exe', 'nodes-cli.exe'}
            require(type(manifest['agent_available']) is bool, 'agent flag type')
            if manifest['agent_available']:
                exes.add('nodes-agent.exe')
            require(exes == {n for n in records if n.lower().endswith('.exe')}, 'executable set')
            for n in exes:
                data = inner.read(n)
                offset = struct.unpack_from('<I', data, 60)[0]
                require(data[:2] == b'MZ' and data[offset:offset+6] == b'PE\0\0\x64\x86', 'not x64 PE: ' + n)
        signature = read_json(outer, 'signature-status.json')
        expected = {n: records[n]['sha256'] for n in exes}
        expected[setup] = sums[setup]
        require(len(signature) == len(expected) and {e['name']: e['sha256'] for e in signature} == expected,
                'signature evidence does not match payload')
        require(all(e['status'] in ('Valid', 'NotSigned') for e in signature), 'signature evidence status')
        require(outer.read(setup)[:2] == b'MZ', 'installer not PE')
        report = dict(source=source, build_id=build, version=manifest['version'], channel=manifest['channel'],
                      outer_sha256=digest, zip_sha256=sums[archive], setup_sha256=sums[setup],
                      manifest_entries=len(records), agent_available=manifest['agent_available'],
                      signature_status={e['name']: e['status'] for e in signature}, static='PASS')
        for n in ('installer-evidence/installer-smoke.json', 'portable-update-evidence/portable-update.json'):
            evidence = read_json(outer, n)
            require(evidence['source'] == source, 'CI evidence source mismatch: ' + n)
            report[n] = evidence
        return report, manifest, payload, outer.read(setup), outer.read('installer-evidence/first-vase/vase-radius-36.morph')


def command(exe, args, cwd, env=None, expected=0, timeout=90):
    p = subprocess.run([str(exe), *map(str, args)], cwd=cwd, env=env, capture_output=True, timeout=timeout)
    require(p.returncode == expected, f'{exe} {args}: exit {p.returncode}; {p.stderr[-500:]!r}')
    return p.stdout


def windows(items, work):
    import winreg as w
    require(os.name == 'nt', 'Windows execution unavailable')
    system = Path(os.environ['SystemRoot'])
    sys32 = system / 'System32'
    env = dict(os.environ, PATH=str(sys32) + ';' + str(system))
    groups = command(sys32 / 'whoami.exe', ['/groups', '/fo', 'csv', '/nh'], work, env)
    require(b'S-1-5-32-544' not in groups, 'Administrators group present (even deny-only)')
    ps = sys32 / 'WindowsPowerShell/v1.0/powershell.exe'
    def offline():
        result = command(ps, ['-NoProfile', '-NonInteractive', '-Command',
            "$ErrorActionPreference='Stop'; @(Get-NetAdapter | Where-Object Status -eq 'Up').Count"], work, env)
        require(result.strip() == b'0', 'network adapter is up or state unknown')
    offline()
    local = Path(os.environ['LOCALAPPDATA'])
    require(any('\u3040' <= c <= '\u9fff' for c in str(local)), 'Japanese LocalAppData profile required')
    root, data = local / 'Programs/NODES', local / 'NODES'
    prog = r'Software\Classes\07egta.NODES.Morph\shell\open\command'
    arp = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\07egta.NODES.'
    choice = r'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.morph\UserChoice'
    openwith = r'Software\Classes\.morph\OpenWithProgids'
    def value(hive, key, name):
        try:
            with w.OpenKey(hive, key, 0, w.KEY_READ | w.KEY_WOW64_64KEY) as k:
                return w.QueryValueEx(k, name)
        except FileNotFoundError:
            return None
    cu, lm = w.HKEY_CURRENT_USER, w.HKEY_LOCAL_MACHINE
    def reg(hive, build):
        return value(hive, arp + build, 'InstallLocation')
    brands = {i[0]['build_id']: brand(i[1]) for i in items}
    def shortcut(build):
        return Path(os.environ['APPDATA']) / 'Microsoft/Windows/Start Menu/Programs' / f'{brands[build]} ({build}).lnk'
    require(not root.exists() and not data.exists() and value(cu, prog, '') is None and
            value(cu, openwith, '07egta.NODES.Morph') is None, 'not a clean disposable profile')
    require(all(reg(h, i[0]['build_id']) is None for i in items for h in (cu, lm)) and
            all(not shortcut(i[0]['build_id']).exists() for i in items), 'existing install registration')
    baseline = [value(cu, choice, n) for n in ('ProgId', 'Hash')]
    data.mkdir()
    sentinel = data / 'qa-settings-sentinel.txt'
    sentinel.write_bytes(b'preserve settings')
    project = work / '作品.morph'
    project.write_bytes(items[0][4])
    project_hash = sha(project.read_bytes())
    def preserved():
        require(sentinel.read_bytes() == b'preserve settings' and sha(project.read_bytes()) == project_hash,
                'settings or project changed')
        require([value(cu, choice, n) for n in ('ProgId', 'Hash')] == baseline, 'UserChoice changed')
    def payload_check(folder, manifest):
        require(json.loads((folder/'MANIFEST.json').read_text(encoding='utf-8-sig')) == manifest, 'installed manifest')
        for e in manifest['files']:
            b = (folder / e['path']).read_bytes()
            require(len(b) == e['bytes'] and sha(b) == e['sha256'], 'installed hash: ' + e['path'])
    cwd = work / '別 作業場所'
    cwd.mkdir()
    def smoke(folder, label, gui):
        offline()
        gui = json.loads(command(folder/f'{gui}.exe', ['--node-catalog'], cwd, env))
        cli = json.loads(command(folder/'nodes-cli.exe', ['catalog'], cwd, env))
        require(bool(gui) and cli.get('ok') is True and gui == cli.get('result', {}).get('catalog'), 'catalog mismatch')
        command(folder/'nodes-cli.exe', ['validate', project], cwd, env)
        out = work / (label + '.stl')
        command(folder/'nodes-cli.exe', ['export-stl', project, out], cwd, env)
        require(out.is_file() and out.stat().st_size > 84, 'missing/empty STL')
        offline()
        preserved()
    portable, installed = [], []
    for i, (report, manifest, payload, setup, _) in enumerate(items):
        build = report['build_id']
        folder = work / ('日本語 ZIP ' + build)
        with zipfile.ZipFile(io.BytesIO(payload)) as z:
            names(z)
            z.extractall(folder)
        payload_check(folder, manifest)
        smoke(folder, f'zip-{i}', brands[build])
        require(reg(cu, build) is None and reg(lm, build) is None and not shortcut(build).exists()
                and value(cu, prog, '') is None, 'portable unexpectedly registered')
        portable.append(folder)
    if len(portable) == 2:
        payload_check(portable[0], items[0][1])
        smoke(portable[0], 'zip-old-after-new', brand(items[0][1]))
    for folder in portable:
        shutil.rmtree(folder)
    preserved()
    for i, (report, manifest, _, setup, _) in enumerate(items):
        build = report['build_id']
        installer = work / f'日本語 {build} Setup.exe'
        installer.write_bytes(setup)
        folder = root / build
        command(installer, ['/S'], cwd, env)
        payload_check(folder, manifest)
        require(reg(cu, build)[0].casefold() == str(folder).casefold() and reg(lm, build) is None and shortcut(build).is_file(), 'registration')
        require(value(cu, prog, '')[0] == f'"{folder}\\{brands[build]}.exe" "%1"' and value(cu, openwith, '07egta.NODES.Morph') is not None, 'association')
        command(installer, ['/S'], cwd, env, expected=2)
        payload_check(folder, manifest)
        smoke(folder, f'nsis-{i}', brands[build])
        installed.append((folder, manifest))
    for i, (folder, manifest) in enumerate(installed):
        payload_check(folder, manifest)
        unknown = folder / 'keep-user-file.txt'
        unknown.write_bytes(b'keep me')
        command(folder/'Uninstall.exe', ['/S'], cwd, env)
        build = manifest['build_id']
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline and (reg(cu, build) is not None or (folder/'Uninstall.exe').exists()):
            time.sleep(0.25)
        require(reg(cu, build) is None and reg(lm, build) is None and not shortcut(build).exists(), 'uninstall registration remains')
        require(all(not (folder/n).exists() for n in ['MANIFEST.json', 'Uninstall.exe'] + [e['path'] for e in manifest['files']]), 'uninstall payload remains')
        require(unknown.read_bytes() == b'keep me', 'uninstall deleted user file')
        if i+1 < len(installed):
            nxt, nm = installed[i+1]
            require(value(cu, prog, '')[0] == f'"{nxt}\\{brand(nm)}.exe" "%1"', 'old uninstall broke current association')
            payload_check(nxt, nm)
            smoke(nxt, 'remaining', brand(nm))
        else:
            require(value(cu, prog, '') is None and value(cu, openwith, '07egta.NODES.Morph') is None, 'association remains')
        preserved()
    offline()
    return {'headless': 'PASS', 'standard_user': 'PASS', 'japanese_profile': 'PASS', 'no_up_adapters_at_probes': 'PASS',
            'zip_lifecycle': 'PASS', 'nsis_lifecycle': 'PASS', 'interactive_gui': 'NOT_RUN',
            'distinct_version_project_compatibility': 'PASS' if len(items)==2 and items[0][0]['version'] != items[1][0]['version'] else 'NOT_RUN',
            'automatic_update': 'NOT_RUN',
            'distinct_build_side_by_side': 'PASS' if len(items)==2 else 'NOT_RUN'}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--artifact', nargs=3, action='append', required=True, metavar=('ZIP', 'SOURCE', 'SHA256'), help='oldest first; one or two published candidates')
    p.add_argument('--windows-disposable-vm', action='store_true', help='destructive test on a clean, disconnected, standard-user Japanese-profile VM only')
    p.add_argument('--report', required=True, type=Path)
    a = p.parse_args()
    result = {'static': 'NOT_RUN', 'windows': 'NOT_RUN'}
    try:
        require(1 <= len(a.artifact) <= 2, 'one or two artifacts required')
        items = [audit(*x) for x in a.artifact]
        require(len({x[0]['build_id'] for x in items}) == len(items), 'duplicate build')
        result.update(static='PASS', artifacts=[x[0] for x in items])
        if a.windows_disposable_vm:
            require(os.name == 'nt', 'Windows execution unavailable')
            work = Path(tempfile.mkdtemp(prefix='NODES QA 日本 '))
            result['windows_workdir'] = str(work)
            result['windows'] = windows(items, work)
    except Exception as exc:
        result['error'] = f'{type(exc).__name__}: {exc}'
        if result['static'] != 'PASS':
            result['static'] = 'FAIL'
        elif a.windows_disposable_vm:
            result['windows'] = 'FAIL' if os.name == 'nt' else 'NOT_RUN'
    a.report.write_text(json.dumps(result, ensure_ascii=False, indent=2)+'\n', encoding='utf-8')
    print(json.dumps(result, ensure_ascii=True))
    return 1 if 'error' in result else 0


if __name__ == '__main__':
    raise SystemExit(main())
