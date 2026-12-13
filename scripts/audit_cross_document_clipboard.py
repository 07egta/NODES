#!/usr/bin/env python3
"""Native Open/Paste fixture; standard-library only, not a NODES runtime test.

Generate in a new scratch directory:
  python audit_cross_document_clipboard.py generate clipboard-case
Open source.morph in NODES, select only Copy number and Copy add, then Ctrl+C.
Use the same instance's Open command to open target.morph (not a new process).
With no text editor focused, Ctrl+V twice. Save As pasted.morph in the scratch
folder (never overwrite the input fixtures). Evaluate each pasted Add: 3.75,
not 48.25 or 98.25. The original target Add remains 46. Verify the saved graph:
  python audit_cross_document_clipboard.py verify clipboard-case pasted.morph
The second path is relative to the scratch directory unless absolute.
  python audit_cross_document_clipboard.py self-test

Pinned main ce63f51c848f4d91eea199396165a292f2e11f2d: app.rs perform() and
recovery clear clipboard and marker, so native cross-document paste is blocked
by inspection. insert_nodes(..., false) remaps explicit internal wires and
omits external ones. Existing #1219 owns the production fix and New/Paste
unit test; #1576 owns placement/typed endpoints, #1457 integration. This
fixture specifically exercises Open into a populated independently saved graph
with colliding IDs, outgoing and incoming boundaries, repeat paste, and a
saved-output oracle. No codec/Cluster/production edits. Not a CI GUI test.
"""
import argparse
import copy
import json
from pathlib import Path


def node(i, kind, name, params, inputs):
    return dict(id=i, kind=kind, name=name, position=[320.0 * i, 20.0],
                params=params, inputs=inputs, preview=True)


def project(name, nodes):
    return dict(schema_version=1, name=name, graph=dict(nodes=nodes, next_id=4),
                pan=[32.0, 100.0], zoom=0.7)


def source():
    return project('Clipboard source', [
        node(0, 'number', 'External 91', {'value': 91.0}, {}),
        node(1, 'number', 'Copy number', {'value': 7.25}, {}),
        node(2, 'add', 'Copy add', {'a': 0.0, 'b': -3.5}, {'a': 1, 'b': 0}),
        node(3, 'multiply', 'External sink', {'a': 0.0, 'b': 2.0}, {'a': 2}),
    ])


def target():
    return project('Clipboard target', [
        node(0, 'number', 'Target external 41', {'value': 41.0}, {}),
        node(1, 'number', 'Target sentinel 9', {'value': 9.0}, {}),
        node(2, 'add', 'Target add', {'a': 0.0, 'b': 5.0}, {'a': 0}),
        node(3, 'multiply', 'Target sink', {'a': 0.0, 'b': 2.0}, {'a': 2}),
    ])


def check(ok, message):
    if not ok:
        raise ValueError(message)


def normalized(n):
    return dict(script='', cluster=None, off=False, baked=None, **{
        k: v for k, v in n.items() if k not in ('script', 'cluster', 'off', 'baked')
    }) | {k: n[k] for k in ('script', 'cluster', 'off', 'baked') if k in n}


def verify_output(actual):
    check(actual['schema_version'] == 1, 'Unexpected project schema')
    g = actual['graph']
    nodes = g['nodes']
    by_id = {n['id']: normalized(n) for n in nodes}
    check(len(nodes) == 8 and set(by_id) == set(range(8)),
          'Expected four original and four fresh nodes (IDs 4..7)')
    check(g['next_id'] == 8, 'Unexpected ID allocator state')
    for n in target()['graph']['nodes']:
        check(by_id[n['id']] == normalized(n), 'Original target changed: ' + n['name'])
    for n_id, a_id in ((4, 5), (6, 7)):
        for old, new in ((1, n_id), (2, a_id)):
            expected = normalized(source()['graph']['nodes'][old])
            expected.update(id=new, position=by_id[new]['position'])
            expected['inputs'] = {} if old == 1 else {'a': n_id}
            check(by_id[new] == expected, 'Pasted node differs: ' + str(new))
    for key in ('groups', 'notes', 'clusters'):
        check(not g.get(key), 'Unexpected graph metadata: ' + key)


def self_test():
    # Exercise the oracle with constructed positive/negative samples; this is
    # not an actual NODES output or a simulated claim of GUI success.
    expected = target()
    g = expected['graph']
    for i in (4, 6):
        for n in copy.deepcopy(source()['graph']['nodes'][1:3]):
            n['id'] = i + n['id'] - 1
            n['inputs'] = {'a': i} if n['kind'] == 'add' else {}
            g['nodes'].append(n)
    g['next_id'] = 8
    verify_output(expected)
    for mut in (
        lambda x: x['graph']['nodes'][5]['inputs'].update(b=0),
        lambda x: x['graph']['nodes'][7]['inputs'].update(a=4),
        lambda x: x['graph']['nodes'][4]['params'].update(value=9.0),
        lambda x: x['graph']['nodes'][3]['inputs'].update(a=5),
        lambda x: x['graph']['nodes'][6].update(id=4),
        lambda x: x['graph'].update(next_id=7),
    ):
        damaged = copy.deepcopy(expected)
        mut(damaged)
        try:
            verify_output(damaged)
        except ValueError:
            continue
        raise RuntimeError('Oracle accepted a deliberately incorrect output')
    print('Oracle self-test: 1 positive + 6 negative cases passed (no GUI execution)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    sub.add_parser('self-test')
    sub.add_parser('generate').add_argument('directory', type=Path)
    verify = sub.add_parser('verify')
    verify.add_argument('directory', type=Path)
    verify.add_argument('output', type=Path)
    args = parser.parse_args()
    if args.command == 'self-test':
        self_test()
    elif args.command == 'generate':
        args.directory.mkdir()
        for name, data in [('source', source()), ('target', target())]:
            with (args.directory / (name + '.morph')).open('x', encoding='utf-8') as f:
                json.dump(data, f, indent=2, allow_nan=False)
    else:
        for name, expected in [('source', source()), ('target', target())]:
            actual = json.loads((args.directory / (name + '.morph')).read_text(encoding='utf-8'))
            check(actual == expected, 'Input fixture changed: ' + name)
        output = args.directory / args.output
        verify_output(json.loads(output.read_text(encoding='utf-8')))
        print('Saved graph matches the repeat-paste structural oracle')


if __name__ == '__main__':
    main()
