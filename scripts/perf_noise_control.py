#!/usr/bin/env python3
"""Advisory A/A noise control for existing NODES benchmark evidence (no timings taken)."""
import argparse
import hashlib
import json
import math
import re
import statistics
from pathlib import Path

DOMAINS = ('startup', 'evaluation', 'geometry', 'memory', 'ui')
ENV_KEYS = ('machine', 'os', 'cpu', 'toolchain', 'profile')
ENGINE_METRICS = {
    'chain': ('cold_ms', 'warm_ms', 'edit_last_ms', 'edit_first_ms'),
    **{f'flow{n}': ('cold_ms', 'warm_ms', 'cutoff_ms', 'tail_ms') for n in (100, 1000, 10000)},
    'wide': ('one_thread_ms', 'eight_threads_ms'), 'cancel': ('stop_ms',),
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique_object(pairs):
    obj = {}
    for key, value in pairs:
        require(key not in obj, f'duplicate JSON key: {key}')
        obj[key] = value
    return obj


def invalid_constant(value):
    raise ValueError(f'nonfinite JSON constant: {value}')


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_object, parse_constant=invalid_constant)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def hex_id(value, size):
    return isinstance(value, str) and re.fullmatch(f'[0-9a-f]{{{size}}}', value) is not None


def numeric(value):
    return type(value) in (int, float) and 0 <= value <= 1e100 and math.isfinite(value)


def validate(report):
    require(isinstance(report, dict) and type(report.get('schema')) is int and report['schema'] == 1,
            'unknown evidence schema')
    for key in ('a_sha', 'b_sha'):
        require(hex_id(report.get(key), 40), f'full SHA required: {key}')
    require(hex_id(report.get('evidence_sha256'), 64), 'raw evidence digest required')
    require(nonempty(report.get('session')), 'session identity required')
    env = report.get('environment')
    require(isinstance(env, dict) and all(nonempty(env.get(k)) for k in ENV_KEYS)
            and all(nonempty(v) for v in env.values()), 'incomplete environment')
    warmup = report.get('warmup_pairs')
    require(type(warmup) is int and warmup >= 1, 'excluded warmup required')
    orders = report.get('orders')
    require(isinstance(orders, list) and len(orders) >= 7
            and all(x in ('AB', 'BA') for x in orders)
            and all(a != b for a, b in zip(orders, orders[1:])), 'need >=7 alternating pairs')
    metrics = report.get('metrics')
    require(isinstance(metrics, list) and metrics, 'no measured metrics')
    indexed = {}
    for m in metrics:
        require(isinstance(m, dict), 'metric must be an object')
        domain, name = m.get('domain'), m.get('name')
        require(domain in DOMAINS and nonempty(name), 'invalid metric identity')
        key = (domain, name)
        require(key not in indexed, f'duplicate metric: {key}')
        require(m.get('unit') in ('ms', 'bytes', 'percent') and nonempty(m.get('protocol'))
                and hex_id(m.get('fixture_sha256'), 64), f'incomplete definition: {key}')
        require(numeric(m.get('relative')) and 0 < m['relative'] <= 1
                and numeric(m.get('floor')) and m['floor'] > 0, f'invalid threshold: {key}')
        for side in ('a', 'b'):
            vals = m.get(side)
            require(isinstance(vals, list) and len(vals) == len(orders)
                    and all(numeric(x) for x in vals), f'invalid samples: {key}/{side}')
        indexed[key] = m
    return indexed


def compare(aa, ab):
    controls, candidates = validate(aa), validate(ab)
    require(aa['a_sha'] == aa['b_sha'] == ab['a_sha'] and ab['a_sha'] != ab['b_sha'],
            'A/A must use the exact A/B baseline; A/B must have distinct SHAs')
    for key in ('session', 'environment', 'warmup_pairs'):
        require(aa[key] == ab[key], f'campaign mismatch: {key}')
    require(aa['evidence_sha256'] != ab['evidence_sha256'], 'reused raw evidence')
    rows = []
    for key in sorted(controls.keys() | candidates.keys()):
        c, m = controls.get(key), candidates.get(key)
        row = {'domain': key[0], 'name': key[1]}
        if c is None or m is None:
            row['status'] = 'unmeasured_control' if c is None else 'unmeasured_candidate'
        else:
            fields = ('unit', 'protocol', 'fixture_sha256', 'relative', 'floor')
            require(all(c[k] == m[k] for k in fields), f'metric definition mismatch: {key}')
            a, b = statistics.median(m['a']), statistics.median(m['b'])
            threshold = max(m['floor'], m['relative'] * a)
            noise = max(abs(x - y) for x, y in zip(c['a'], c['b']))
            pooled = c['a'] + c['b']
            center = statistics.median(pooled)
            drift = abs(center - a)
            control_spread = max(abs(x - center) for x in pooled)
            baseline_spread = max(abs(x - a) for x in m['a'])
            exceeding = sum(y - x >= max(m['floor'], m['relative'] * x)
                            for x, y in zip(m['a'], m['b']))
            n = len(m['a'])
            median_exceeds = b - a >= threshold
            if max(noise, drift, control_spread, baseline_spread) >= threshold:
                status = 'inconclusive_noise'
            elif median_exceeds and exceeding * 10 >= 7 * n:
                status = 'regression_candidate'
            elif median_exceeds or exceeding * 10 >= 3 * n:
                status = 'inconclusive_mixed'
            else:
                status = 'no_regression_detected'
            row.update({k: m[k] for k in fields})
            row.update(status=status, baseline_median=a, candidate_median=b,
                       control_max_pair_difference=noise, control_baseline_drift=drift,
                       control_max_deviation=control_spread, baseline_max_deviation=baseline_spread,
                       threshold=threshold, exceeding_pairs=exceeding, pair_count=n)
        rows.append(row)
    coverage = {d: [r['status'] for r in rows if r['domain'] == d] or ['unmeasured'] for d in DOMAINS}
    statuses = {s for values in coverage.values() for s in values}
    overall = ('regression_candidate' if 'regression_candidate' in statuses else
               'no_regression_detected' if statuses == {'no_regression_detected'} else 'inconclusive')
    return {'schema': 1, 'advisory_only': True, 'overall': overall, 'coverage': coverage,
            'metrics': rows, 'control': aa, 'comparison': ab}


def import_engine(path, metadata):
    """Adapt the existing main compare_engine_perf.py JSON; metadata is operator-declared."""
    raw = read(path)
    expected = {f'{group}.{key}' for group, keys in ENGINE_METRICS.items() for key in keys}
    require(raw['samples'] == 7 and set(raw['metrics']) == expected
            and raw['profile'] == 'cargo test (not release)', 'unsupported engine report')
    require(raw['relative_threshold'] == 0.25 and raw['absolute_threshold_ms'] == 0.5,
            'unexpected engine thresholds')
    require(hex_id(metadata.get('harness_sha256'), 64), 'harness digest required')
    env = dict(metadata['environment'])
    env.update(engine_platform=raw['platform'], engine_rustc=raw['rustc'],
               engine_cpus=str(raw['logical_cpus']), engine_profile=raw['profile'])
    metrics = [{'domain': 'evaluation', 'name': name, 'unit': 'ms',
                'protocol': 'compare_engine_perf.py dev one warmup ' + metadata['harness_sha256'],
                'fixture_sha256': metadata['fixture_sha256'], 'relative': raw['relative_threshold'],
                'floor': raw['absolute_threshold_ms'], 'a': values['base_ms'], 'b': values['candidate_ms']}
               for name, values in sorted(raw['metrics'].items())]
    report = {'schema': 1, 'a_sha': raw['base_sha'], 'b_sha': raw['candidate_sha'],
              'evidence_sha256': digest(path), 'session': metadata['session'], 'environment': env,
              'warmup_pairs': 1, 'orders': ['AB', 'BA'] * 3 + ['AB'], 'metrics': metrics}
    validate(report)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='action', required=True)
    c = sub.add_parser('compare')
    c.add_argument('control', type=Path)
    c.add_argument('comparison', type=Path)
    i = sub.add_parser('import-engine')
    i.add_argument('input', type=Path)
    i.add_argument('metadata', type=Path)
    for p in (c, i):
        p.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.action == 'compare':
            report = compare(read(args.control), read(args.comparison))
        else:
            report = import_engine(args.input, read(args.metadata))
        # Exclusive creation protects the original evidence and prior results.
        payload = json.dumps(report, indent=2, allow_nan=False) + '\n'
        with args.output.open('x', encoding='utf-8') as f:
            f.write(payload)
        if args.action == 'compare':
            print(report['overall'])
            return {'regression_candidate': 1, 'inconclusive': 2, 'no_regression_detected': 0}[report['overall']]
        return 0
    except (ValueError, KeyError, TypeError, OSError) as exc:
        parser.exit(2, f'invalid or unavailable evidence: {exc}\n')


if __name__ == '__main__':
    raise SystemExit(main())
