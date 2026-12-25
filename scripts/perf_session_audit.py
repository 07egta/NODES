#!/usr/bin/env python3
"""Capture existing NODES probes and replay independent sessions (Python 3.10+)."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import tempfile
import time
import tomllib

WARMUP = 1
RUNS = 7
SOURCES = ('examples/coverage_perf.rs', 'examples/feather_memory_benchmark.rs',
           'src/canvas_perf.rs')
CANVAS = {'small-grid': 60, 'large-grid': 12000, 'long-empty-wires': 24,
          'large-data-tree-wires': 24}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def checked(value):
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError(f'invalid metric: {value!r}')
    return value


def coverage(raw, sha):
    data = json.loads(raw)
    if (data['status'] != 'MEASURED' or data['workload_schema_version'] != 2
            or data['source_revision'] != sha
            or data['build_scope']['compiled_source_revision'] != sha
            or data['build_scope']['debug_assertions'] is not False):
        raise ValueError('invalid coverage evidence or revision')
    rows = data['samples']
    if sorted(row['requested_nodes'] for row in rows) != sorted([10, 100, 1000, 10000, data['max_nodes']]):
        raise ValueError('coverage fixture mismatch')
    result = {}
    for row in rows:
        n = row['requested_nodes']
        if row['status'] != 'MEASURED' or row['warm_cache_hits'] != n or row['slider_samples'] != 50:
            raise ValueError('invalid graph workload')
        for key in ('cold_evaluate_ms', 'warm_evaluate_ms', 'slider_p50_ms'):
            result[f'eval.{n}.{key}'] = checked(row[key])
    for group, keys in {'mesh': ('area_center_ms', 'topology_audit_ms', 'subdivide_ms'),
                        'data_tree': ('flatten_ms', 'graft_ms', 'unflatten_ms')}.items():
        row = data['additional_workloads'][group]
        if row['status'] != 'MEASURED':
            raise ValueError('invalid workload')
        for key in keys:
            result[f'{group}.{key}'] = checked(row[key])
    return result


def canvas(raw):
    result = {}
    for name, nodes in CANVAS.items():
        matches = re.findall(r'(?m)(?:^|[ \t])' + re.escape(name) + r' nodes=(\d+) frames=(\d+) p50_ms=(\S+) p95_ms=(\S+) ', raw)
        if len(matches) != 1 or tuple(map(int, matches[0][:2])) != (nodes, 80):
            raise ValueError(f'missing/changed canvas fixture: {name}')
        for key, val in zip(('p50_ms', 'p95_ms'), matches[0][2:]):
            result[f'ui.cpu_canvas.{name}.{key}'] = checked(float(val))
    return result


def memory(raw, peak):
    match = re.fullmatch(r'iterations=1000 items=16384 checksum=(\S+) elapsed_ms=(\S+)\s*', raw)
    if not match or float(match[1]) != 16383000 or int(peak.strip()) <= 0:
        raise ValueError('invalid Feather checksum')
    return {'memory.feather_peak_rss_kib': checked(int(peak.strip())),
            'memory.feather_elapsed_ms': checked(float(match[2]))}


def startup(raw, elapsed):
    if raw.splitlines().count('frame-rendered') != 1:
        raise ValueError('no unique rendered-frame marker')
    return {'startup.verified_probe_exit_ms': checked(elapsed)}


def run(args, cwd, env, timeout=1800, log_prefix=None):
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True, timeout=timeout)
    if log_prefix is not None:
        log_prefix.with_suffix('.stdout').write_bytes(result.stdout)
        log_prefix.with_suffix('.stderr').write_bytes(result.stderr)
    if result.returncode:
        raise RuntimeError(f'{args[0]} failed ({result.returncode}): {result.stderr[-4000:]!r}')
    return result.stdout.decode('utf-8'), result.stderr.decode('utf-8', errors='replace')


def save(path, data):
    with path.open('x', encoding='utf-8') as stream:
        json.dump(data, stream, indent=2, allow_nan=False, sort_keys=True)
        stream.write('\n')


def gui_binary(root):
    '''NODES3D, or NODES in checkouts from before the December 2026 rename.'''
    manifest = tomllib.loads((Path(root) / 'Cargo.toml').read_text(encoding='utf-8'))
    return manifest['package'].get('default-run', 'NODES')


def capture(repo, output, gui, environment_label):
    repo, output = repo.resolve(), output.resolve()
    if output == repo or repo in output.parents:
        raise ValueError('output must be outside checkout')
    env = dict(os.environ)
    # Ignore inherited build overrides rather than silently comparing profiles.
    overrides = [key for key in env if key.startswith(('CARGO_PROFILE_', 'CARGO_TARGET_'))
                 or key in ('RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER')]
    if overrides:
        raise ValueError(f'remove build overrides: {overrides}')
    env.update(CARGO_INCREMENTAL='0', CARGO_TERM_COLOR='never')
    git = lambda *args: run(['git', *args], repo, env)[0].strip()
    sha = git('rev-parse', 'HEAD')
    if not re.fullmatch(r'[0-9a-f]{40}', sha) or git('status', '--porcelain'):
        raise ValueError('a clean full-SHA checkout is required')
    compiler = run(['rustc', '-Vv'], repo, env)[0].strip()
    env.update(NODES_SOURCE_SHA=sha, NODES_RUSTC_VERSION=compiler)
    cpu = platform.processor() or os.environ.get('PROCESSOR_IDENTIFIER')
    if Path('/proc/cpuinfo').exists():
        cpu = next((line.split(':', 1)[1].strip() for line in Path('/proc/cpuinfo').read_text().splitlines()
                    if line.startswith('model name')), cpu)
    output.mkdir(parents=True, exist_ok=False)
    report = {'schema': 1, 'sha': sha, 'started_ns': time.time_ns(), 'warmup': WARMUP, 'runs': RUNS,
              'environment': {'host': platform.node(), 'platform': platform.platform(), 'machine': platform.machine(),
                              'cpu': cpu, 'logical_cpus': os.cpu_count(), 'rustc': compiler,
                              'cargo': run(['cargo', '-V'], repo, env)[0].strip(),
                              'profile': 'release --locked', 'gui_software_requested': gui,
                              'operator_environment': environment_label,
                              'shared_ci': os.getenv('CI', '').lower() == 'true',
                              'runner_image': os.getenv('ImageVersion')},
              'fixtures': {p: digest(repo / p) for p in SOURCES}, 'samples': [], 'unmeasured': {
                  'display_fps_input_latency': 'headless CPU canvas is not displayed FPS or input-to-photon'}}
    # Source hash is not the build configuration; keep lock/config evidence separately.
    report['build_inputs'] = {p: digest(repo / p) for p in ('Cargo.toml', 'Cargo.lock', 'src/startup.rs')}
    linux_memory = platform.system() == 'Linux' and Path('/usr/bin/time').is_file()
    if not linux_memory:
        report['unmeasured']['memory'] = 'GNU time peak RSS unavailable; Windows working set not inferred'
    if not gui:
        report['unmeasured']['startup'] = 'opt-in real desktop required'
    with tempfile.TemporaryDirectory(prefix='nodes-perf-target-') as tmp:
        env['CARGO_TARGET_DIR'] = tmp
        cargo = ['cargo', 'build', '--release', '--locked', '--example', 'coverage_perf']
        if linux_memory:
            cargo += ['--example', 'feather_memory_benchmark']
        if gui:
            cargo += ['--bin', gui_binary(repo)]
        out, err = run(cargo, repo, env)
        (output / 'build.log').write_text(out + err, encoding='utf-8')
        cmd = ['cargo', 'test', '--release', '--locked', '--bin', gui_binary(repo), '--no-run', '--message-format=json']
        out, err = run(cmd, repo, env)
        (output / 'canvas-build.log').write_text(out + err, encoding='utf-8')
        binaries = [j['executable'] for j in map(json.loads, out.splitlines())
                    if j.get('reason') == 'compiler-artifact' and j.get('executable')
                    and j['target']['name'] == gui_binary(repo) and j['profile']['test']]
        if len(binaries) != 1:
            raise ValueError('expected one canvas test executable')
        ext = '.exe' if os.name == 'nt' else ''
        release = Path(tmp) / 'release'
        cov = release / 'examples' / ('coverage_perf' + ext)
        feather = release / 'examples' / ('feather_memory_benchmark' + ext)
        app = release / (gui_binary(repo) + ext)
        report['binaries'] = {p.name: digest(p) for p in [cov, Path(binaries[0])] + ([feather] if linux_memory else []) + ([app] if gui else [])}
        for index in range(-WARMUP, RUNS):
            folder = output / (f'warmup-{abs(index)}' if index < 0 else f'run-{index}')
            folder.mkdir()
            def probe(name, args, probe_env=env, timeout=1800):
                raw, _ = run(args, repo, probe_env, timeout, folder / name)
                return raw
            values = coverage(probe('coverage', [str(cov)]), sha)
            values.update(canvas(probe('canvas', [binaries[0], 'canvas::perf::benchmark_canvas_pan', '--exact', '--ignored', '--nocapture', '--test-threads=1'])))
            if linux_memory:
                peak = folder / 'peak-rss-kib.txt'
                raw = probe('feather', ['/usr/bin/time', '-f', '%M', '-o', str(peak), str(feather)], {**env, 'LC_ALL': 'C'})
                values.update(memory(raw, peak.read_text()))
            if gui:
                profile = folder / 'profile'
                profile.mkdir()
                marker = folder / 'startup.log'
                started = time.perf_counter_ns()
                probe('startup', [str(app), '--startup-probe', str(marker), '--software-rendering'],
                      {**env, 'LOCALAPPDATA': str(profile), 'XDG_DATA_HOME': str(profile)}, 40)
                elapsed = (time.perf_counter_ns() - started) / 1e6
                values.update(startup(marker.read_text(), elapsed))
                save(folder / 'startup-time.json', elapsed)
            if index >= 0:
                report['samples'].append(values)
        if git('rev-parse', 'HEAD') != sha or git('status', '--porcelain'):
            raise ValueError('checkout changed during capture')
    report['ended_ns'] = time.time_ns()
    save(output / 'session.json', report)


def replay(folder):
    report = json.loads((folder / 'session.json').read_text(encoding='utf-8'))
    if report['schema'] != 1 or report['runs'] != RUNS or report['warmup'] != WARMUP:
        raise ValueError('unsupported session protocol')
    if not re.fullmatch(r'[0-9a-f]{40}', report['sha']) or report['started_ns'] >= report['ended_ns']:
        raise ValueError('bad provenance')
    values = []
    for index in range(-WARMUP, RUNS):
        p = folder / (f'warmup-{abs(index)}' if index < 0 else f'run-{index}')
        read = lambda name: (p / name).read_text(encoding='utf-8')
        row = coverage(read('coverage.stdout'), report['sha'])
        row.update(canvas(read('canvas.stdout')))
        if 'memory' not in report['unmeasured']:
            row.update(memory(read('feather.stdout'), read('peak-rss-kib.txt')))
        if 'startup' not in report['unmeasured']:
            row.update(startup(read('startup.log'), json.loads(read('startup-time.json'))))
        if index >= 0:
            values.append(row)
    if values != report['samples'] or any(set(row) != set(values[0]) for row in values):
        raise ValueError('saved metrics do not match raw evidence')
    return report


def assess(a, b, key):
    av = [checked(row[key]) for row in a['samples']]
    bv = [checked(row[key]) for row in b['samples']]
    am, bm = statistics.median(av), statistics.median(bv)
    # Median absolute deviation estimates session jitter; separate units for RSS/time.
    mad = max(statistics.median(abs(x - am) for x in av), statistics.median(abs(x - bm) for x in bv))
    floor = 1024 if key.endswith('_kib') else 0.5
    threshold = max(floor, 0.25 * am, 3 * mad)
    if bm - am >= threshold and min(bv) > statistics.median(av):
        status = 'suspect'
    elif bm - am >= max(floor, 0.25 * am) or mad > max(floor, 0.10 * am):
        status = 'noisy'
    else:
        status = 'no_signal'
    return {'baseline_median': am, 'candidate_median': bm, 'mad_max': mad,
            'threshold': threshold, 'status': status}


def compare(a1, b1, b2, a2):
    sessions = (a1, b1, b2, a2)
    if a1['sha'] != a2['sha'] or b1['sha'] != b2['sha']:
        raise ValueError('AB/BA revisions differ')
    for a, b in zip(sessions, sessions[1:]):
        if a['ended_ns'] > b['started_ns']:
            raise ValueError('sessions must be sequential AB/BA')
    for s in sessions[1:]:
        for field in ('environment', 'fixtures', 'unmeasured'):
            if s[field] != a1[field]:
                raise ValueError(f'incomparable {field}')
    keys = set(a1['samples'][0])
    if not keys or any(set(s['samples'][0]) != keys for s in sessions):
        raise ValueError('incomparable metric sets')
    metrics = {}
    for key in sorted(keys):
        first, second = assess(a1, b1, key), assess(a2, b2, key)
        statuses = (first['status'], second['status'])
        status = ('repeatable_suspect' if statuses == ('suspect', 'suspect') else
                  'no_signal' if statuses == ('no_signal', 'no_signal') else 'inconclusive')
        metrics[key] = {'ab': first, 'ba': second, 'status': status}
    return {'baseline_sha': a1['sha'], 'candidate_sha': b1['sha'], 'advisory_only': True,
            'environment': a1['environment'], 'unmeasured': a1['unmeasured'], 'metrics': metrics}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    collect = sub.add_parser('capture')
    collect.add_argument('checkout', type=Path)
    collect.add_argument('output', type=Path)
    collect.add_argument('--desktop-software-startup', action='store_true')
    collect.add_argument('--environment-label', required=True, help='machine, power plan, graphics driver and build configuration')
    comp = sub.add_parser('compare')
    comp.add_argument('sessions', nargs=4, type=Path, metavar='ABBA_SESSION')
    comp.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if args.command == 'capture':
        capture(args.checkout, args.output, args.desktop_software_startup, args.environment_label)
    else:
        save(args.output, compare(*(replay(p) for p in args.sessions)))


if __name__ == '__main__':
    main()
