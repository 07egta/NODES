"""Synthetic evidence only: exercise comparison contracts, not NODES performance."""
import copy
import json
import tempfile
import unittest
from pathlib import Path

from perf_noise_control import DOMAINS, ENGINE_METRICS, compare, import_engine, read, validate


def report(aa=False, candidate=10.0):
    return {'schema': 1, 'a_sha': 'a' * 40, 'b_sha': ('a' if aa else 'b') * 40,
            'session': 'synthetic-session', 'evidence_sha256': ('1' if aa else '2') * 64,
            'environment': {k: 'synthetic' for k in ('machine', 'os', 'cpu', 'toolchain', 'profile')},
            'warmup_pairs': 1, 'orders': ['AB', 'BA'] * 3 + ['AB'],
            'metrics': [{'domain': d, 'name': 'fixture', 'unit': 'bytes' if d == 'memory' else 'ms',
                         'protocol': 'synthetic fixed input', 'fixture_sha256': 'f' * 64,
                         'relative': .25, 'floor': .5, 'a': [10.] * 7, 'b': [candidate] * 7}
                        for d in DOMAINS]}


class Contracts(unittest.TestCase):
    def test_stable_and_regression(self):
        aa = report(True)
        self.assertEqual(compare(aa, report())['overall'], 'no_regression_detected')
        r = compare(aa, report(candidate=13.))
        self.assertEqual(r['overall'], 'regression_candidate')
        self.assertTrue(r['advisory_only'])
        self.assertEqual(r['metrics'][0]['exceeding_pairs'], 7)

    def test_noisy_control_and_drift(self):
        for control in ([10.] * 6 + [15.], [16.] * 7):
            aa = report(True)
            aa['metrics'][0]['b'] = control
            if control[0] == 16.:
                aa['metrics'][0]['a'] = control
            result = compare(aa, report(candidate=13.))
            self.assertEqual(result['coverage']['startup'], ['inconclusive_noise'])

    def test_common_mode_noise(self):
        aa, ab = report(True), report(candidate=13.)
        aa['metrics'][0]['a'] = aa['metrics'][0]['b'] = [10.] * 6 + [16.]
        self.assertEqual(compare(aa, ab)['coverage']['startup'], ['inconclusive_noise'])
        aa = report(True)
        ab['metrics'][0]['a'] = [10.] * 6 + [16.]
        self.assertEqual(compare(aa, ab)['coverage']['startup'], ['inconclusive_noise'])

    def test_mixed(self):
        ab = report()
        ab['metrics'][0]['b'] = [13.] * 4 + [10.] * 3
        r = compare(report(True), ab)
        self.assertEqual(r['coverage']['startup'], ['inconclusive_mixed'])
        self.assertEqual(r['overall'], 'inconclusive')

    def test_missing_is_not_pass(self):
        aa, ab = report(True), report()
        aa['metrics'].pop(0)
        ab['metrics'].pop(1)
        aa['metrics'].pop(1)
        ab['metrics'].pop(1)
        r = compare(aa, ab)
        self.assertEqual(r['coverage']['startup'], ['unmeasured_control'])
        self.assertEqual(r['coverage']['evaluation'], ['unmeasured_candidate'])
        self.assertEqual(r['coverage']['geometry'], ['unmeasured'])
        self.assertEqual(r['overall'], 'inconclusive')

    def test_campaign_mismatch(self):
        for k, v in [('a_sha', 'c' * 40), ('b_sha', 'a' * 40), ('session', 'other'),
                     ('environment', dict(report()['environment'], cpu='other')),
                     ('warmup_pairs', 2), ('evidence_sha256', '1' * 64)]:
            ab = report()
            ab[k] = v
            with self.subTest(k=k), self.assertRaises(ValueError):
                compare(report(True), ab)

    def test_metric_mismatch(self):
        for k, v in [('fixture_sha256', 'e' * 64), ('protocol', 'changed'), ('unit', 'bytes'),
                     ('relative', .3), ('floor', 2)]:
            ab = report()
            ab['metrics'][0][k] = v
            with self.subTest(k=k), self.assertRaises(ValueError):
                compare(report(True), ab)

    def test_invalid_samples_and_pairs(self):
        for v in ([float('nan')] * 7, [float('inf')] * 7, [-1] * 7, [True] * 7, [10] * 6):
            ab = report()
            ab['metrics'][0]['a'] = v
            with self.subTest(v=v), self.assertRaises(ValueError):
                validate(ab)
        ab = report()
        ab['orders'] = ['AB'] * 7
        with self.assertRaises(ValueError):
            validate(ab)

    def test_duplicate_metrics_and_json(self):
        ab = report()
        ab['metrics'].append(copy.deepcopy(ab['metrics'][0]))
        with self.assertRaises(ValueError):
            validate(ab)
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / 'bad.json'
            p.write_text('{"schema":1,"schema":1}', encoding='utf-8')
            with self.assertRaises(ValueError):
                read(p)

    def test_engine_adapter(self):
        raw = {'base_sha': 'a' * 40, 'candidate_sha': 'b' * 40, 'samples': 7,
               'platform': 'synthetic', 'rustc': 'synthetic', 'logical_cpus': 2,
               'profile': 'cargo test (not release)', 'relative_threshold': .25,
               'absolute_threshold_ms': .5,
               'metrics': {f'{g}.{k}': {'base_ms': [10] * 7, 'candidate_ms': [10] * 7}
                           for g, keys in ENGINE_METRICS.items() for k in keys}}
        metadata = {'session': 'synthetic', 'environment': report()['environment'],
                    'fixture_sha256': 'f' * 64, 'harness_sha256': 'e' * 64}
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / 'engine.json'
            p.write_text(json.dumps(raw), encoding='utf-8')
            r = import_engine(p, metadata)
            self.assertEqual(len(r['metrics']), 19)
            self.assertTrue(all(m['domain'] == 'evaluation' for m in r['metrics']))
            self.assertEqual(r['metrics'][0]['a'], [10] * 7)
            raw['metrics'].pop(next(iter(raw['metrics'])))
            p.write_text(json.dumps(raw), encoding='utf-8')
            with self.assertRaises(ValueError):
                import_engine(p, metadata)


if __name__ == '__main__':
    unittest.main()
