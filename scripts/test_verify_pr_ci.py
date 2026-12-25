"""Independent synthetic API cases for the SHA-bound Check evidence gate."""
import copy
import unittest

import verify_pr_ci as v

REPO = '07egta/NODES'
HEAD, BASE, CANDIDATE, OLD, BLOB = ('a' * 40, 'b' * 40, 'c' * 40, 'd' * 40, 'e' * 40)
RUNS = 'actions/workflows/7/runs'
ATTEMPT = 'actions/runs/42/attempts/2'
JOBS = ATTEMPT + '/jobs'
ARTIFACTS = 'actions/runs/42/artifacts'
PR = 'pulls/99'
MAIN = 'git/ref/heads/main'
COMMIT = 'git/commits/' + CANDIDATE
WORKFLOW_FILE = 'contents/' + v.WORKFLOW
SUCCESS = {'status': 'completed', 'conclusion': 'success'}


def listing(key, items):
    return {'total_count': len(items), key: items}


class Fixture:
    def __init__(self):
        repo = {'id': 10, 'full_name': REPO}
        head = {'repo': repo, 'sha': HEAD, 'ref': 'develop/test'}
        base = {'repo': repo, 'sha': OLD, 'ref': 'main'}
        run = dict(SUCCESS, id=42, run_number=100, run_attempt=2, workflow_id=7,
                   path=v.WORKFLOW, event='pull_request', head_sha=HEAD, head_branch=head['ref'],
                   repository=repo, head_repository=repo,
                   pull_requests=[{'number': 99, 'head': head, 'base': base}],
                   run_started_at='2026-12-08T00:00:00Z')
        jobs = [dict(SUCCESS, id=101 + i, run_id=42, run_attempt=2, head_sha=HEAD, name=name,
                     steps=[dict(SUCCESS, name=step) for step in steps])
                for i, (name, steps) in enumerate(v.REQUIRED.items())]
        artifacts = [{'id': 201 + i, 'name': f'NODES3D-{name}-x64-{CANDIDATE}', 'expired': False,
                      'created_at': '2026-12-08T00:01:00Z', 'workflow_run': {
                          'id': 42, 'head_sha': HEAD, 'repository_id': 10, 'head_repository_id': 10}}
                     for i, name in enumerate(v.REQUIRED)]
        self.data = {MAIN: {'object': {'sha': BASE}}, PR: {'number': 99, 'state': 'open', 'draft': True,
                     'head': head, 'base': base, 'mergeable': True, 'merge_commit_sha': CANDIDATE},
                     'actions/workflows/windows.yml': {'id': 7, 'name': 'Check', 'path': v.WORKFLOW, 'state': 'active'},
                     RUNS: listing('workflow_runs', [run]), ATTEMPT: copy.deepcopy(run),
                     JOBS: listing('jobs', jobs), ARTIFACTS: listing('artifacts', artifacts),
                     COMMIT: {'sha': CANDIDATE, 'parents': [{'sha': BASE}, {'sha': HEAD}]},
                     WORKFLOW_FILE: {'type': 'file', 'sha': BLOB}}
        self.calls = []
        self.override = {}

    def __call__(self, path, **params):
        self.calls.append((path, params))
        if path in self.override:
            return self.override[path](params)
        return copy.deepcopy(self.data[path])

    @property
    def run(self):
        return self.data[RUNS]['workflow_runs'][0]

    @property
    def jobs(self):
        return self.data[JOBS]['jobs']

    @property
    def artifacts(self):
        return self.data[ARTIFACTS]['artifacts']

    def check(self, expected=HEAD):
        return v.audit(self, REPO, 99, expected)


class EvidenceTests(unittest.TestCase):
    def assert_hold(self, fixture, reason, expected=HEAD):
        row = fixture.check(expected)
        self.assertEqual(row['verdict'], 'HOLD', row)
        self.assertTrue(row['reason'].startswith(reason), row)

    def test_pass_and_stale_reported_base(self):
        f = Fixture()
        row = f.check()
        self.assertEqual(row['verdict'], 'EXACT_CHECK_PASS', row)
        self.assertEqual(row['pr_reported_base'], OLD)
        self.assertEqual(row['main'], BASE)
        self.assertEqual(row['artifact_ids'], [201, 202])
        self.assertEqual(sum(p == MAIN for p, _ in f.calls), 2)

    def test_expected_head(self):
        self.assert_hold(Fixture(), 'expected_head_mismatch', OLD)

    def test_no_run(self):
        f = Fixture()
        f.data[RUNS] = listing('workflow_runs', [])
        self.assert_hold(f, 'no_exact_pr_run')

    def test_non_success_runs(self):
        for status, conclusion in [('completed', x) for x in ('failure', 'cancelled', 'skipped', 'neutral', 'timed_out', 'action_required', 'stale', None)] + [('queued', None), ('in_progress', None), ('in_progress', 'success')]:
            with self.subTest(status=status, conclusion=conclusion):
                f = Fixture()
                f.run.update(status=status, conclusion=conclusion)
                self.assert_hold(f, 'latest_run_not_success')

    def test_newer_failure_overrides_old_success(self):
        f = Fixture()
        new = dict(f.run, id=43, run_number=101, conclusion='cancelled')
        f.data[RUNS] = listing('workflow_runs', [f.run, new])
        self.assert_hold(f, 'latest_run_not_success')

    def test_run_identity(self):
        for field, value in [('head_sha', OLD), ('event', 'push'), ('workflow_id', 8), ('path', '.github/workflows/fake.yml')]:
            with self.subTest(field=field):
                f = Fixture()
                f.run[field] = value
                self.assert_hold(f, 'run_query_mismatch')
        f = Fixture()
        f.run['pull_requests'] = []
        self.assert_hold(f, 'missing_pr_association')
        f = Fixture()
        f.run['pull_requests'][0]['number'] = 100
        self.assert_hold(f, 'no_exact_pr_run')
        f = Fixture()
        f.run['pull_requests'][0]['head'] = dict(f.run['pull_requests'][0]['head'], sha=OLD)
        self.assert_hold(f, 'run_pr_identity_mismatch')

    def test_candidate_and_workflow(self):
        for parents in [[OLD, HEAD], [HEAD, BASE], [BASE], [BASE, HEAD, OLD]]:
            with self.subTest(parents=parents):
                f = Fixture()
                f.data[COMMIT]['parents'] = [{'sha': s} for s in parents]
                self.assert_hold(f, 'candidate_parents_mismatch')
        f = Fixture()
        f.override[WORKFLOW_FILE] = lambda p: {'type': 'file', 'sha': OLD if p['ref'] == CANDIDATE else BLOB}
        self.assert_hold(f, 'workflow_changed_by_pr')

    def test_attempt_mismatch(self):
        f = Fixture()
        f.data[ATTEMPT]['run_attempt'] = 1
        self.assert_hold(f, 'attempt_identity_mismatch')

    def test_job_mismatch_and_missing(self):
        for field, value in [('run_attempt', 1), ('run_id', 43), ('head_sha', OLD)]:
            with self.subTest(field=field):
                f = Fixture()
                f.jobs[1][field] = value
                self.assert_hold(f, 'job_identity_mismatch')
        f = Fixture()
        f.data[JOBS] = listing('jobs', f.jobs[:1])
        self.assert_hold(f, 'missing_or_extra_jobs')
        f = Fixture()
        f.jobs[1]['name'] = 'linux'
        self.assert_hold(f, 'missing_or_extra_jobs')

    def test_job_and_step_non_success(self):
        for conclusion in ('skipped', 'cancelled', 'failure', 'neutral', None):
            with self.subTest(conclusion=conclusion):
                f = Fixture()
                f.jobs[1]['conclusion'] = conclusion
                self.assert_hold(f, 'job_not_success')
                f = Fixture()
                f.jobs[0]['steps'][0]['conclusion'] = conclusion
                self.assert_hold(f, 'required_step_not_success')
        f = Fixture()
        f.jobs[0]['steps'].pop(0)
        self.assert_hold(f, 'required_step_not_success')

    def test_artifact_mismatch(self):
        f = Fixture()
        f.artifacts[1]['name'] = 'NODES3D-windows-x64-' + OLD
        self.assert_hold(f, 'candidate_artifact_missing_or_ambiguous')
        for field, value in [('expired', True), ('created_at', '2026-12-07T23:59:59Z')]:
            with self.subTest(field=field):
                f = Fixture()
                f.artifacts[1][field] = value
                self.assert_hold(f, 'artifact_identity_or_age_mismatch')
        for field, value in [('id', 43), ('head_sha', OLD), ('repository_id', 11), ('head_repository_id', 11)]:
            with self.subTest(field=field):
                f = Fixture()
                f.artifacts[1]['workflow_run'][field] = value
                self.assert_hold(f, 'artifact_identity_or_age_mismatch')

    def test_races(self):
        for path, reason, new in [(MAIN, 'main_changed', {'object': {'sha': OLD}}),
                                  (PR, 'pr_changed', dict(Fixture().data[PR], merge_commit_sha=OLD)),
                                  (RUNS, 'latest_run_changed', listing('workflow_runs', [dict(Fixture().run, run_attempt=3)])),
                                  (ATTEMPT, 'attempt_changed', dict(Fixture().run, conclusion='cancelled'))]:
            with self.subTest(path=path):
                f = Fixture()
                f.override[path] = lambda p, path=path, new=new: copy.deepcopy(new if sum(x == path for x, _ in f.calls) > 1 else f.data[path])
                self.assert_hold(f, reason)

    def test_api_error_and_malformed(self):
        f = Fixture()
        def unavailable(_):
            raise v.Hold('api_http_403')
        f.override[JOBS] = unavailable
        self.assert_hold(f, 'api_http_403')
        f = Fixture()
        f.data[JOBS] = None
        self.assert_hold(f, 'invalid_api_payload')

    def test_pagination(self):
        first = [{'id': n} for n in range(1, 101)]
        second = [{'id': 101}]
        def getter(path, **p):
            return {'total_count': 101, 'items': first if p['page'] == 1 else second}
        self.assertEqual(len(v.pages(getter, 'x', 'items')), 101)
        for count, last in [(102, second), (101, [{'id': 1}]), (1001, second)]:
            with self.subTest(count=count, last=last):
                def bad(path, **p):
                    return {'total_count': count if p['page'] == 2 or count == 1001 else 101,
                            'items': first if p['page'] == 1 else last}
                with self.assertRaises(v.Hold):
                    v.pages(bad, 'x', 'items')
        f = Fixture()
        f.data[RUNS]['total_count'] = 2
        self.assert_hold(f, 'incomplete_or_changed_pages')


if __name__ == '__main__':
    unittest.main(verbosity=2)
