#!/usr/bin/env python3
"""Read-only dependency health evidence; Python 3.11+, Git, optional Cargo."""
import argparse
from collections import defaultdict
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import unittest


def inventory(lock):
    groups = defaultdict(list)
    for p in lock['package']:
        groups[p['name']].append(p['version'])
    return {'packages': len(lock['package']), 'names': len(groups),
            'duplicates': {n: sorted(set(v)) for n, v in sorted(groups.items())
                           if len(set(v)) > 1},
            'registry_packages': sum(p.get('source', '').startswith(('registry+', 'sparse+'))
                                     for p in lock['package'])}


def version(value):
    if not isinstance(value, str) or not re.fullmatch(r'\d+\.\d+(?:\.\d+)?', value):
        return None
    parts = tuple(map(int, value.split('.')))
    return parts + (0,) * (3 - len(parts))


def msrv_candidates(metadata, minimum):
    resolved = {n['id'] for n in metadata['resolve']['nodes']}
    rows = []
    for p in metadata['packages']:
        if p['id'] not in resolved:
            continue
        declared = p.get('rust_version')
        parsed = version(declared)
        if parsed is None or parsed > minimum:
            rows.append({'name': p['name'], 'version': p['version'],
                         'rust_version': declared,
                         'status': 'unknown' if parsed is None else 'above_declared_minimum'})
    return sorted(rows, key=lambda p: (p['name'], p['version']))


def git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args], timeout=30)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inputs(root):
    paths = git(root, 'ls-files', '-z').decode('utf-8').split('\0')
    return {p: digest((root / p).read_bytes()) for p in paths
            if p == 'Cargo.lock' or Path(p).name in ('Cargo.toml', 'rust-toolchain', 'rust-toolchain.toml')
            or p.startswith('.cargo/')}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--output', type=Path, required=True, help='new directory outside checkout')
    ap.add_argument('--resolve', action='store_true', help='run locked Cargo resolution and existing license audit')
    ap.add_argument('--online', action='store_true', help='allow Cargo registry access instead of offline')
    ap.add_argument('--check-msrv', action='store_true', help='try native Windows MSRV cargo check; requires installed toolchain')
    ap.add_argument('--db', type=Path, help='clean local RustSec advisory-db Git checkout')
    ap.add_argument('--db-rev', help='exact advisory database commit, required with --db')
    args = ap.parse_args()
    root = Path(git(Path.cwd(), 'rev-parse', '--show-toplevel').decode().strip()).resolve()
    out = args.output.resolve()
    if out == root or root in out.parents:
        ap.error('--output must be outside the repository')
    if bool(args.db) != bool(args.db_rev) or (args.db_rev and not re.fullmatch(r'[0-9a-f]{40}', args.db_rev)):
        ap.error('--db and full --db-rev must be supplied together')
    if git(root, 'status', '--porcelain', '--untracked-files=all'):
        ap.error('use a clean trusted checkout')
    before = inputs(root)
    sha = git(root, 'rev-parse', 'HEAD').decode().strip()
    lock = tomllib.loads((root / 'Cargo.lock').read_text(encoding='utf-8'))
    manifest = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))
    minimum = manifest['package']['rust-version']
    if version(minimum) is None:
        ap.error('unsupported rust-version declaration')
    db = args.db.resolve() if args.db else None
    if db and (git(db, 'rev-parse', 'HEAD').decode().strip() != args.db_rev or
               git(db, 'status', '--porcelain', '--untracked-files=all')):
        ap.error('advisory database checkout must be clean and match --db-rev')
    out.mkdir(parents=True, exist_ok=False)
    report = {'schema': 1, 'source_sha': sha, 'utc': datetime.now(timezone.utc).isoformat(),
              'input_sha256': before, 'lock': inventory(lock), 'declared_msrv': minimum,
              'steps': {}, 'msrv_candidates': {}, 'advisory_db_sha': args.db_rev,
              'requested': {'resolve': args.resolve, 'online': args.online,
                            'check_msrv': args.check_msrv, 'rustsec': bool(db)},
              'limits': ['Lock inventory includes inactive and other-platform packages.',
                         'Metadata candidates are not proof of compilation or feature necessity.',
                         'License evidence is not legal approval; RustSec is not reachability analysis.',
                         'No runtime, GPU driver, binary linkage or yanked-crate audit.']}

    def run(name, cmd, cwd=root, timeout=900):
        row = {'command': cmd, 'status': 'unverified'}
        report['steps'][name] = row
        try:
            with (out / (name + '.stdout')).open('wb') as stdout, (out / (name + '.stderr')).open('wb') as stderr:
                result = subprocess.run(cmd, cwd=cwd, stdout=stdout, stderr=stderr, timeout=timeout, check=False)
            row.update(exit_code=result.returncode, status='success' if result.returncode == 0 else 'nonzero')
        except (OSError, subprocess.TimeoutExpired) as e:
            row['reason'] = type(e).__name__
        return row['status'] == 'success'

    def read_json(name):
        try:
            return json.loads((out / (name + '.stdout')).read_bytes())
        except (OSError, ValueError):
            return None

    try:
        run('rustc', ['rustc', '-Vv'])
        run('cargo', ['cargo', '-V'])
        flags = ['--locked'] + ([] if args.online else ['--offline'])
        if args.resolve:
            if run('metadata-all', ['cargo', 'metadata', '--format-version', '1', *flags]):
                run('license-inventory', [sys.executable, 'scripts/audit_dependencies.py', '--metadata',
                                          str(out / 'metadata-all.stdout'), '--output', str(out / 'licenses.json')])
            for target in ('x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu'):
                base = ['cargo', 'tree', '-p', 'nodes', '--target', target, *flags]
                run(target + '-duplicates', base + ['--duplicates', '--edges', 'normal,build'])
                run(target + '-features', base + ['--edges', 'normal,build,features'])
                run(target + '-active', base + ['--edges', 'normal,build', '--prefix', 'none', '--format', '{p} | {f}'])
                name = target + '-metadata'
                if run(name, ['cargo', 'metadata', '--format-version', '1', '--filter-platform', target, *flags]):
                    try:
                        report['msrv_candidates'][target] = msrv_candidates(read_json(name), version(minimum))
                    except (KeyError, TypeError, ValueError):
                        report['steps'][name]['status'] = 'invalid_metadata'
        if args.check_msrv:
            host = (out / 'rustc.stdout').read_text(encoding='utf-8', errors='replace') if (out / 'rustc.stdout').exists() else ''
            if 'host: x86_64-pc-windows-msvc' in host.splitlines():
                if run('msrv-toolchain', ['rustup', 'run', minimum, 'rustc', '-Vv']):
                    run('msrv-windows-check', ['rustup', 'run', minimum, 'cargo', 'check', '--workspace', '--all-targets',
                                               '--target', 'x86_64-pc-windows-msvc', *flags], timeout=1800)
            else:
                report['steps']['msrv-windows-check'] = {'status': 'unverified', 'reason': 'native Windows MSVC host required'}
        if db:
            # Refuse known configuration locations rather than silently honoring
            # locally configured advisory exclusions or severity thresholds.
            configs = [Path.home() / '.cargo' / 'audit.toml',
                       Path(os.environ.get('CARGO_HOME', str(Path.home() / '.cargo'))) / 'audit.toml']
            configs += [p / '.cargo' / 'audit.toml' for p in (root, out, *out.parents)]
            if any(p.exists() for p in configs):
                report['steps']['rustsec'] = {'status': 'unverified', 'reason': 'local audit configuration present'}
            else:
                run('audit-version', ['cargo', 'audit', '--version'], cwd=out)
                run('rustsec', ['cargo', 'audit', '--file', str(root / 'Cargo.lock'), '--db', str(db),
                                '--no-fetch', '--no-yanked', '--json'], cwd=out)
            raw = read_json('rustsec')
            vulnerabilities = raw.get('vulnerabilities') if isinstance(raw, dict) else None
            report['rustsec_result'] = ('report_returned_review_raw_json' if isinstance(vulnerabilities, dict)
                                        else 'unverified_no_valid_report')
            report['advisory_db_unchanged'] = (git(db, 'rev-parse', 'HEAD').decode().strip() == args.db_rev and
                                              not git(db, 'status', '--porcelain', '--untracked-files=all'))
    finally:
        report['inputs_unchanged'] = inputs(root) == before and git(root, 'rev-parse', 'HEAD').decode().strip() == sha
        report['checkout_clean_after'] = not git(root, 'status', '--porcelain', '--untracked-files=all')
        (out / 'summary.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n', encoding='utf-8')
    if not report['inputs_unchanged'] or not report['checkout_clean_after']:
        return 3
    # Exit zero means requested commands completed, not dependency approval.
    if any(s['status'] != 'success' for n, s in report['steps'].items() if n not in ('cargo', 'rustc')):
        return 2
    if db and (report.get('rustsec_result') != 'report_returned_review_raw_json' or not report['advisory_db_unchanged']):
        return 2
    return 0


class Tests(unittest.TestCase):
    def test_inventory(self):
        p = [{'name': 'a', 'version': v} for v in ('1.0.0', '2.0.0', '2.0.0')]
        self.assertEqual(inventory({'package': p})['duplicates'], {'a': ['1.0.0', '2.0.0']})
        self.assertEqual(inventory({'package': p})['packages'], 3)

    def test_versions(self):
        self.assertLess(version('1.88'), version('1.100.0'))
        self.assertEqual(version('1.88'), version('1.88.0'))
        self.assertIsNone(version('1.88-beta'))

    def test_metadata(self):
        p = [{'id': str(i), 'name': str(i), 'version': '1.0.0', 'rust_version': v}
             for i, v in enumerate(('1.88', '1.89', None, '1.100'))]
        m = {'packages': p, 'resolve': {'nodes': [{'id': str(i)} for i in range(3)]}}
        self.assertEqual([r['name'] for r in msrv_candidates(m, version('1.88'))], ['1', '2'])


if __name__ == '__main__':
    if sys.argv[1:] == ['--self-test']:
        unittest.main(argv=[sys.argv[0]])
    else:
        sys.exit(main())
