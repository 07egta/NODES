#!/usr/bin/env python3
"""Read-only, fail-closed NODES Check evidence for explicit PRs (Python 3.9+)."""
import argparse
import datetime as dt
import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request

WORKFLOW = '.github/workflows/windows.yml'
REQUIRED = {
    'linux': ('Verify checked-out source', 'Check formatting', 'Check all targets',
              'Check Clippy warnings', 'Test all targets', 'Upload Linux development artifact'),
    'windows': ('Verify checked-out source', 'Test all targets', 'Build Windows desktop and console applications',
                'Package and independently reread Windows ZIP', 'Upload Windows development artifact'),
}


class Hold(Exception):
    pass


def require(ok, reason):
    if not ok:
        raise Hold(reason)


def sha(s):
    require(isinstance(s, str) and re.fullmatch(r'[0-9a-f]{40}', s), 'invalid_sha')
    return s


def positive(n):
    require(type(n) is int and n > 0, 'invalid_id')
    return n


def passed(obj):
    return obj.get('status') == 'completed' and obj.get('conclusion') == 'success'


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Api:
    def __init__(self, repo):
        self.root = 'https://api.github.com/repos/' + repo + '/'
        self.opener = urllib.request.build_opener(NoRedirect())
        self.headers = {'Accept': 'application/vnd.github+json', 'User-Agent': 'nodes-pr-ci-evidence',
                        'X-GitHub-Api-Version': '2022-11-28'}
        token = os.environ.get('GH_TOKEN') or os.environ.get('GITHUB_TOKEN')
        if token:
            self.headers['Authorization'] = 'Bearer ' + token

    def __call__(self, path, **params):
        url = self.root + path + ('?' + urllib.parse.urlencode(params) if params else '')
        try:
            with self.opener.open(urllib.request.Request(url, headers=self.headers, method='GET'), timeout=20) as r:
                return json.load(r)
        except urllib.error.HTTPError as exc:
            raise Hold('api_http_' + str(exc.code)) from None
        except (OSError, ValueError) as exc:
            raise Hold('api_unavailable_' + type(exc).__name__) from None


def pages(get, path, key, **params):
    seen, rows, total = set(), [], None
    for page in range(1, 11):
        response = get(path, per_page=100, page=page, **params)
        count, items = response['total_count'], response[key]
        require(type(count) is int and 0 <= count <= 1000 and isinstance(items, list)
                and len(items) <= 100 and (total is None or total == count), 'incomplete_or_changed_pages')
        total = count
        for row in items:
            ident = positive(row['id'])
            require(ident not in seen, 'duplicate_page_id')
            seen.add(ident)
            rows.append(row)
        if len(rows) == total:
            return rows
        require(len(items) == 100 and len(rows) < total, 'incomplete_or_changed_pages')
    raise Hold('pagination_limit')


def main_sha(get):
    return sha(get('git/ref/heads/main')['object']['sha'])


def identity(pr, number, repo):
    require(pr['number'] == number and pr['state'] == 'open', 'pr_not_open_or_wrong_number')
    h, b = pr['head'], pr['base']
    require(h['repo']['full_name'].lower() == repo.lower() == b['repo']['full_name'].lower()
            and h['repo']['id'] == b['repo']['id'] and b['ref'] == 'main', 'unsupported_repo_or_base')
    require(pr['mergeable'] is True, 'candidate_not_mergeable_or_unknown')
    return (sha(h['sha']), sha(pr['merge_commit_sha']), positive(b['repo']['id']), h['ref'], pr['draft'])


def run_key(run):
    return (positive(run['run_number']), positive(run['id']), positive(run['run_attempt']),
            run['status'], run['conclusion'])


def latest(get, workflow_id, number, head, repo_id, branch):
    rows = pages(get, f'actions/workflows/{workflow_id}/runs', 'workflow_runs',
                 event='pull_request', head_sha=head)
    candidates = []
    for r in rows:
        require(r['workflow_id'] == workflow_id and r['path'].split('@')[0] == WORKFLOW
                and r['head_sha'] == head and r['event'] == 'pull_request', 'run_query_mismatch')
        if r['head_branch'] != branch or r['head_repository']['id'] != repo_id:
            continue
        require(r['repository']['id'] == repo_id, 'run_repo_mismatch')
        prs = r['pull_requests']
        require(isinstance(prs, list) and prs, 'missing_pr_association')
        matches = [p for p in prs if p['number'] == number]
        if not matches:
            continue
        require(len(matches) == 1 and matches[0]['head']['sha'] == head
                and matches[0]['head']['repo']['id'] == repo_id
                and matches[0]['base']['repo']['id'] == repo_id
                and matches[0]['base']['ref'] == 'main', 'run_pr_identity_mismatch')
        candidates.append(r)
    require(candidates, 'no_exact_pr_run')
    require(len({run_key(r)[0] for r in candidates}) == len(candidates), 'ambiguous_run_order')
    return max(candidates, key=lambda r: run_key(r)[0])


def candidate_check(get, candidate, base, head):
    obj = get('git/commits/' + candidate)
    require(obj['sha'] == candidate and [p['sha'] for p in obj['parents']] == [base, head],
            'candidate_parents_mismatch')
    base_file = get('contents/' + WORKFLOW, ref=base)
    tested_file = get('contents/' + WORKFLOW, ref=candidate)
    require(base_file['type'] == tested_file['type'] == 'file'
            and sha(base_file['sha']) == sha(tested_file['sha']), 'workflow_changed_by_pr')


def timestamp(s):
    t = dt.datetime.fromisoformat(s.replace('Z', '+00:00'))
    require(t.tzinfo is not None, 'invalid_timestamp')
    return t


def audit(get, repo, number, expected=None):
    result = {'pr': number, 'expected_head': expected, 'verdict': 'HOLD', 'reason': None}
    try:
        base = main_sha(get)
        p = get(f'pulls/{number}')
        ident = identity(p, number, repo)
        head, candidate, repo_id, branch, draft = ident
        result.update(head=head, main=base, candidate=candidate, draft=draft, pr_reported_base=p['base']['sha'])
        require(expected is None or expected == head, 'expected_head_mismatch')
        wf = get('actions/workflows/windows.yml')
        require(wf['path'] == WORKFLOW and wf['name'] == 'Check' and wf['state'] == 'active', 'workflow_not_active')
        wid = positive(wf['id'])
        run = latest(get, wid, number, head, repo_id, branch)
        key = run_key(run)
        _, rid, attempt, status, conclusion = key
        result.update(run_id=rid, run_attempt=attempt, run_status=status, run_conclusion=conclusion,
                      run_url=f'https://github.com/{repo}/actions/runs/{rid}')
        require(passed(run), 'latest_run_not_success')
        candidate_check(get, candidate, base, head)
        attempt_path = f'actions/runs/{rid}/attempts/{attempt}'
        detail = get(attempt_path)
        require(run_key(detail) == key and detail['head_sha'] == head and detail['workflow_id'] == wid
                and detail['event'] == 'pull_request' and detail['path'].split('@')[0] == WORKFLOW,
                'attempt_identity_mismatch')
        started = timestamp(detail['run_started_at'])
        jobs = pages(get, attempt_path + '/jobs', 'jobs')
        require(len(jobs) == len(REQUIRED) and {j['name'] for j in jobs} == set(REQUIRED), 'missing_or_extra_jobs')
        result['jobs'] = []
        for job in jobs:
            result['jobs'].append({'id': job['id'], 'name': job['name'], 'conclusion': job['conclusion']})
            require(job['run_id'] == rid and job['run_attempt'] == attempt and job['head_sha'] == head,
                    'job_identity_mismatch')
            require(passed(job), 'job_not_success:' + job['name'])
            for name in REQUIRED[job['name']]:
                steps = [s for s in job['steps'] if s['name'] == name]
                require(len(steps) == 1 and passed(steps[0]), 'required_step_not_success:' + job['name'] + ':' + name)
        artifacts = pages(get, f'actions/runs/{rid}/artifacts', 'artifacts')
        result['artifact_ids'] = []
        for platform in REQUIRED:
            name = f'NODES3D-{platform}-x64-{candidate}'
            matching = [a for a in artifacts if a['name'] == name]
            require(len(matching) == 1, 'candidate_artifact_missing_or_ambiguous:' + platform)
            a = matching[0]
            link = a['workflow_run']
            require(a['expired'] is False and link['id'] == rid and link['head_sha'] == head
                    and link['repository_id'] == repo_id and link['head_repository_id'] == repo_id
                    and timestamp(a['created_at']) >= started, 'artifact_identity_or_age_mismatch:' + platform)
            result['artifact_ids'].append(a['id'])
        require(run_key(latest(get, wid, number, head, repo_id, branch)) == key, 'latest_run_changed')
        require(run_key(get(attempt_path)) == key, 'attempt_changed')
        require(identity(get(f'pulls/{number}'), number, repo) == ident, 'pr_changed')
        require(main_sha(get) == base, 'main_changed')
        result['verdict'] = 'EXACT_CHECK_PASS'
    except Hold as exc:
        result['reason'] = str(exc)
    except (KeyError, TypeError, ValueError, AttributeError, IndexError) as exc:
        result['reason'] = 'invalid_api_payload:' + type(exc).__name__
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('targets', nargs='+', help='PR number or PR@full-head-SHA; explicit audited set only')
    parser.add_argument('--repo', default='07egta/NODES')
    args = parser.parse_args()
    if not re.fullmatch(r'[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+', args.repo) or any(x in ('.', '..') for x in args.repo.split('/')):
        parser.error('invalid repository')
    targets = {}
    for target in args.targets:
        m = re.fullmatch(r'([1-9][0-9]*)(?:@([0-9a-f]{40}))?', target)
        if not m or int(m[1]) in targets:
            parser.error('invalid or duplicate target')
        targets[int(m[1])] = m[2]
    get = Api(args.repo)
    rows = [audit(get, args.repo, n, h) for n, h in targets.items()]
    count = sum(r['verdict'] == 'EXACT_CHECK_PASS' for r in rows)
    print(json.dumps({'schema': 1, 'repo': args.repo, 'observed_at': dt.datetime.now(dt.timezone.utc).isoformat(),
                      'audited_count': len(rows), 'exact_check_pass_count': count, 'hold_count': len(rows) - count,
                      'merge_authorized': False, 'results': rows}, indent=2))
    return 0 if count == len(rows) else 1


if __name__ == '__main__':
    raise SystemExit(main())
