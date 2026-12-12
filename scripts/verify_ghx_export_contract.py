#!/usr/bin/env python3
"""Independent GHX export golden-file checker, not a GHX converter."""
import argparse
from pathlib import Path
import sys
import xml.etree.ElementTree as ET

MAX_BYTES = 8 * 1024 * 1024
FIXTURES = Path(__file__).resolve().parents[1] / 'tests/fixtures/ghx-export'


def archive(data):
    if len(data) > MAX_BYTES or b'\x00' in data:
        raise ValueError('oversized or NUL-containing archive')
    data.decode('utf-8-sig')
    if b'<!DOCTYPE' in data or b'<!ENTITY' in data:
        raise ValueError('DTD/entity declarations are forbidden')
    root = ET.fromstring(data)
    if root.tag != 'Archive' or root.get('name') != 'Root':
        raise ValueError('expected Root Archive')
    return root


def normalized_text(text):
    return text if text and text.strip() else ''


def canonical(element, depth=0):
    """Ignore formatting and physical order of keyed GH_IO dictionary entries.

    Keep explicit indices, all attributes, leaf text, typed value order and
    unknown payloads. This is a strict golden check, not general GHX equality.
    """
    if depth >= 64:
        raise ValueError('archive nesting limit exceeded')
    children = list(element)
    if element.tag in ('items', 'chunks'):
        entry_tag = 'item' if element.tag == 'items' else 'chunk'
        if element.get('count') != str(len(children)):
            raise ValueError(f'{element.tag}: count mismatch')
        keys = set()
        for child in children:
            key = (child.get('name'), child.get('index'))
            if child.tag != entry_tag or not key[0] or key in keys:
                raise ValueError(f'{element.tag}: invalid or duplicate entry')
            keys.add(key)
        children.sort(key=lambda child: (child.get('name'), child.get('index', '')))
    text = normalized_text(element.text) if children else (element.text or '')
    return (element.tag, tuple(sorted(element.attrib.items())), text,
            tuple((canonical(child, depth + 1), normalized_text(child.tail))
                  for child in children))


def read(path):
    with path.open('rb') as stream:
        return archive(stream.read(MAX_BYTES + 1))


def compare(expected, candidate):
    if canonical(expected) != canonical(candidate):
        raise ValueError('GHX archive differs from reviewed golden (including unknown data)')


def chunk(parent, name, index=None):
    return one(parent, 'chunks/chunk', name, index)


def item(parent, name, index=None):
    return one(parent, 'items/item', name, index)


def one(parent, selector, name, index):
    matches = [e for e in parent.findall(selector)
               if e.get('name') == name and e.get('index') == index]
    if len(matches) != 1:
        raise ValueError(f'expected exactly one {name}[{index}]')
    return matches[0]


def objects(root):
    return chunk(chunk(root, 'Definition'), 'DefinitionObjects')


def container(root, index):
    return chunk(chunk(objects(root), 'Object', str(index)), 'Container')


def params(root, index):
    return chunk(container(root, index), 'ParameterData')


def check(condition, message):
    if not condition:
        raise ValueError(message)


def self_test(require_external=False):
    golden = read(FIXTURES / 'multi-output.golden.ghx')
    source = params(golden, 0)
    target = params(golden, 1)
    out = [chunk(source, 'OutputParam', str(i)) for i in range(3)]
    output_guids = [item(p, 'InstanceGuid').text for p in out]
    check(len(set(output_guids)) == 3, 'output GUIDs must be distinct')
    check([item(p, 'Name').text for p in out] == ['X', 'Y', 'Z'], 'output order')
    check(item(source, 'OutputCount').text == '3', 'output count')
    check(item(source, 'OutputId', '1').text != output_guids[1], 'type vs instance GUID')
    first = chunk(target, 'InputParam', '0')
    second = chunk(target, 'InputParam', '1')
    check(item(first, 'SourceCount').text == '2', 'fan-in count')
    check([item(first, 'Source', str(i)).text for i in range(2)] ==
          [output_guids[1], output_guids[0]], 'ordered fan-in')
    check(item(second, 'Source', '0').text == output_guids[1], 'fan-out')
    tree = chunk(second, 'PersistentData')
    check(item(tree, 'Count').text == '3', 'branch count')
    check([item(chunk(tree, 'Branch', str(i)), 'Path').text for i in range(3)] ==
          ['{0;2}', '{4;9}', '{10}'], 'sparse branch paths')
    check(item(chunk(tree, 'Branch', '1'), 'Count').text == '0', 'empty branch')
    check(item(chunk(chunk(tree, 'Branch', '0'), 'Item', '1'), 'number').text ==
          '-2.5', 'item order and value')
    # Exact XML formatting/physical dictionary order is not semantic.
    equivalent = read(FIXTURES / 'multi-output.golden.ghx')
    source_entries = params(equivalent, 0).find('chunks')
    source_entries[:] = reversed(source_entries[:])
    compare(golden, equivalent)
    mutations = (
        lambda r: item(chunk(params(r, 1), 'InputParam', '0'), 'Source', '0').__setattr__('text', output_guids[0]),
        lambda r: item(chunk(params(r, 1), 'InputParam', '0'), 'Source', '0').__setattr__('text', item(container(r, 0), 'InstanceGuid').text),
        lambda r: chunk(params(r, 0), 'OutputParam', '1').set('index', '0'),
        lambda r: item(params(r, 0), 'OutputId', '1').__setattr__('text', output_guids[1]),
        lambda r: params(r, 0).find('chunks').remove(chunk(params(r, 0), 'OutputParam', '2')),
        lambda r: item(chunk(chunk(params(r, 1), 'InputParam', '1'), 'PersistentData'), 'Count').__setattr__('text', '2'),
        lambda r: item(chunk(chunk(chunk(params(r, 1), 'InputParam', '1'), 'PersistentData'), 'Branch', '1'), 'Path').__setattr__('text', '{0}'),
        lambda r: container(r, 2).find('chunks').remove(chunk(container(r, 2), 'OpaquePayload')),
    )
    for index, mutate in enumerate(mutations):
        candidate = read(FIXTURES / 'multi-output.golden.ghx')
        mutate(candidate)
        try:
            compare(golden, candidate)
        except ValueError:
            continue
        raise ValueError(f'mutation {index} was not detected')
    external_path = FIXTURES / 'speckle-sample.ghx'
    if external_path.exists():
        real = read(external_path)
        canonical(real)
        slider = container(real, 1)
        component = container(real, 2)
        port = chunk(component, 'param_input', '0')
        check(item(port, 'Source', '0').text == item(slider, 'InstanceGuid').text,
              'external standalone slider wire')
        check(item(chunk(component, 'param_output', '0'), 'InstanceGuid').text !=
              item(component, 'InstanceGuid').text, 'external output instance identity')
        print('External archive: structural checks passed (not Rhino execution).')
    elif require_external:
        raise ValueError('external fixture missing')
    print(f'Synthetic golden: positive dictionary reorder and {len(mutations)} negative checks passed.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--self-test', action='store_true')
    parser.add_argument('--require-external', action='store_true')
    parser.add_argument('paths', nargs='*', type=Path, metavar='GHX')
    args = parser.parse_args()
    if args.self_test and not args.paths:
        self_test(args.require_external)
    elif not args.self_test and len(args.paths) == 2 and not args.require_external:
        compare(*(read(path) for path in args.paths))
        print('Reviewed GHX golden matches.')
    else:
        parser.error('use --self-test [--require-external] or EXPECTED.ghx CANDIDATE.ghx')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, ET.ParseError, OSError) as error:
        print(f'GHX contract failure: {error}', file=sys.stderr)
        sys.exit(1)
