"""Synthetic protocol tests: no product benchmark numbers are produced."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

import perf_session_audit as audit


A = 'a' * 40
B = 'b' * 40


def coverage_fixture(sha, value):
    return {
        'status': 'MEASURED', 'workload_schema_version': 2,
        'source_revision': sha,
        'build_scope': {'compiled_source_revision': sha, 'debug_assertions': False},
        'max_nodes': 16384,
        'samples': [dict(requested_nodes=n, status='MEASURED', warm_cache_hits=n,
                         slider_samples=50, cold_evaluate_ms=value,
                         warm_evaluate_ms=value, slider_p50_ms=value)
                    for n in (10, 100, 1000, 10000, 16384)],
        'additional_workloads': {
            'mesh': dict(status='MEASURED', area_center_ms=value,
                         topology_audit_ms=value, subdivide_ms=value),
            'data_tree': dict(status='MEASURED', flatten_ms=value,
                              graft_ms=value, unflatten_ms=value),
        },
    }


def canvas_fixture(value):
    return 'test canvas::perf::benchmark_canvas_pan ... ' + '\n'.join(
        f'{name} nodes={nodes} frames=80 p50_ms={value} p95_ms={value} p99_ms={value}'
        for name, nodes in audit.CANVAS.items()) + '\nok\n'


def session(sha, start, value):
    return dict(schema=1, sha=sha, started_ns=start, ended_ns=start + 1,
                warmup=1, runs=7, environment={'host': 'synthetic'},
                fixtures={'fixture': 'synthetic'}, unmeasured={'memory': 'not measured', 'startup': 'not measured'},
                samples=[{'eval.example_ms': v} for v in ([value] * 7 if isinstance(value, int) else value)])


class AuditTests(unittest.TestCase):
    def test_coverage(self):
        data = coverage_fixture(A, 10)
        self.assertEqual(len(audit.coverage(json.dumps(data), A)), 21)
        with self.assertRaises(ValueError):
            audit.coverage(json.dumps(data), B)
        data['samples'][0]['warm_cache_hits'] = 0
        with self.assertRaises(ValueError):
            audit.coverage(json.dumps(data), A)

    def test_canvas(self):
        raw = canvas_fixture(10)
        self.assertEqual(len(audit.canvas(raw)), 8)
        for bad in (raw + raw, raw.replace('frames=80', 'frames=79'), raw.replace('p50_ms=10', 'p50_ms=NaN')):
            with self.assertRaises(ValueError):
                audit.canvas(bad)

    def test_memory(self):
        raw = 'iterations=1000 items=16384 checksum=16383000 elapsed_ms=10.000\n'
        self.assertEqual(audit.memory(raw, '4096\n')['memory.feather_peak_rss_kib'], 4096)
        for bad, peak in ((raw.replace('16383000', '0'), '4096'), (raw, '0')):
            with self.assertRaises(ValueError):
                audit.memory(bad, peak)

    def test_startup(self):
        self.assertEqual(audit.startup('starting\nframe-rendered\r\n', 10), {'startup.verified_probe_exit_ms': 10})
        for bad in ('error: frame-rendered', 'frame-rendered\nframe-rendered'):
            with self.assertRaises(ValueError):
                audit.startup(bad, 10)

    def test_bad_metric(self):
        for value in (float('nan'), float('inf'), -1, True, '10', None):
            with self.assertRaises(ValueError):
                audit.checked(value)

    def test_abba_repeated(self):
        a1, b1, b2, a2 = session(A, 0, 10), session(B, 2, 15), session(B, 4, 15), session(A, 6, 10)
        result = audit.compare(a1, b1, b2, a2)
        self.assertTrue(result['advisory_only'])
        self.assertEqual(result['metrics']['eval.example_ms']['status'], 'repeatable_suspect')
        result = audit.compare(a1, b1, session(B, 4, 10), a2)
        self.assertEqual(result['metrics']['eval.example_ms']['status'], 'inconclusive')
        result = audit.compare(a1, session(B, 2, 10), session(B, 4, 10), a2)
        self.assertEqual(result['metrics']['eval.example_ms']['status'], 'no_signal')

    def test_noisy(self):
        a = session(A, 0, [5, 6, 7, 10, 15, 16, 17])
        b = session(B, 2, [8, 9, 10, 14, 20, 21, 22])
        self.assertEqual(audit.assess(a, b, 'eval.example_ms')['status'], 'noisy')

    def test_incompatible(self):
        a1, b1, b2, a2 = session(A, 0, 10), session(B, 2, 15), session(B, 4, 15), session(A, 6, 10)
        for field, value in (('sha', A), ('environment', {}), ('fixtures', {}), ('unmeasured', {}), ('started_ns', 0)):
            changed = copy.deepcopy(b2)
            changed[field] = value
            with self.assertRaises(ValueError):
                audit.compare(a1, b1, changed, a2)

    def test_replay_raw_and_warmup(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            report = session(A, 0, 10)
            report['samples'] = []
            for i in range(-1, 7):
                p = folder / ('warmup-1' if i < 0 else f'run-{i}')
                p.mkdir()
                v = 999 if i < 0 else 10
                cov = json.dumps(coverage_fixture(A, v))
                canvas = canvas_fixture(v)
                (p / 'coverage.stdout').write_text(cov, encoding='utf-8')
                (p / 'canvas.stdout').write_text(canvas, encoding='utf-8')
                if i >= 0:
                    report['samples'].append({**audit.coverage(cov, A), **audit.canvas(canvas)})
            audit.save(folder / 'session.json', report)
            self.assertEqual(audit.replay(folder), report)
            (folder / 'run-0' / 'coverage.stdout').write_text(json.dumps(coverage_fixture(A, 11)), encoding='utf-8')
            with self.assertRaises(ValueError):
                audit.replay(folder)
            (folder / 'run-0' / 'coverage.stdout').unlink()
            with self.assertRaises(FileNotFoundError):
                audit.replay(folder)


if __name__ == '__main__':
    unittest.main()
