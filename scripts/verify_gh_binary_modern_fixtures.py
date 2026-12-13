#!/usr/bin/env python3
"""Independent structural oracle, not a GH/GHX decoder or GH runtime test."""
from pathlib import Path
import hashlib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests/fixtures/gh-binary-modern-interop"
NUMERIC = "8ec86459-bf01-4409-baee-174d0d2b13d0"
SLIDER = "57da07bd-ecab-415d-9d86-af36d7073abc"
ADD = "a0d62394-a118-422d-abb3-6af115c75b25"


def guid(n):
    return f"d08b0000-0000-4000-8000-{n:012x}"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def entries(node, wrapper, name):
    return [v for v in node.findall(f"./{wrapper}/*") if v.get("name") == name]


def one(node, wrapper, name):
    found = entries(node, wrapper, name)
    require(len(found) == 1, f"expected one {name}")
    return found[0]


def field(node, name):
    return one(node, "items", name).text.strip()


def indexed(node, wrapper, name):
    found = sorted(entries(node, wrapper, name), key=lambda v: int(v.get("index")))
    require([int(v.get("index")) for v in found] == list(range(len(found))),
            f"non-contiguous {name}")
    return found


def verify_xml(path):
    root = ET.parse(path).getroot()
    require(root.tag == "Archive", f"{path.name}: wrong root")
    for wrapper in root.iter():
        if wrapper.tag in ("items", "chunks"):
            require(int(wrapper.get("count")) == len(wrapper),
                    f"{path.name}: incorrect {wrapper.tag} count")
    definition = one(root, "chunks", "Definition")
    collection = one(definition, "chunks", "DefinitionObjects")
    objects = indexed(collection, "chunks", "Object")
    require(int(field(collection, "ObjectCount")) == len(objects), "ObjectCount mismatch")
    kinds, values, ports, targets, types, ids = [], [], {}, [], [], set()
    for index, obj in enumerate(objects):
        kind = field(obj, "GUID")
        kinds.append(kind)
        container = one(obj, "chunks", "Container")
        instance = field(container, "InstanceGuid")
        require(instance not in ids, "duplicate object instance")
        ids.add(instance)
        if kind == SLIDER:
            slider = one(container, "chunks", "Slider")
            require(int(field(container, "SourceCount")) == 0, "slider must be standalone")
            value = float(field(slider, "Value"))
            require(float(field(slider, "Min")) <= value <= float(field(slider, "Max")),
                    "slider outside fixture bounds")
            values.append(value)
            ports[instance] = (index, None)
            continue
        data = one(container, "chunks", "ParameterData")
        ins = indexed(data, "chunks", "InputParam")
        outs = indexed(data, "chunks", "OutputParam")
        require(int(field(data, "InputCount")) == len(ins), "InputCount mismatch")
        require(int(field(data, "OutputCount")) == len(outs), "OutputCount mismatch")
        types.append((tuple(v.text.strip() for v in indexed(data, "items", "InputId")),
                      tuple(v.text.strip() for v in indexed(data, "items", "OutputId"))))
        for i, param in enumerate(outs):
            out_id = field(param, "InstanceGuid")
            require(out_id not in ids, "duplicate output instance")
            ids.add(out_id)
            require(int(field(param, "SourceCount")) == 0, "output has sources")
            ports[out_id] = (index, i)
        for i, param in enumerate(ins):
            in_id = field(param, "InstanceGuid")
            require(in_id not in ids, "duplicate input instance")
            ids.add(in_id)
            sources = indexed(param, "items", "Source")
            require(int(field(param, "SourceCount")) == len(sources), "SourceCount mismatch")
            for j, source in enumerate(sources):
                targets.append((source.text.strip(), index, i, j))
    wires = [(ports.get(source), target, port, slot)
             for source, target, port, slot in targets]
    return kinds, values, wires, types


def git_blob(path, expected, size):
    raw = path.read_bytes()
    require(len(raw) == size, f"{path.name}: changed byte size")
    identity = hashlib.sha1(f"blob {len(raw)}\0".encode() + raw).hexdigest()
    require(identity == expected, f"{path.name}: changed upstream blob")
    print(f"{path.name}: {identity} ({size} bytes)")


def main():
    known_types = ((NUMERIC, NUMERIC), (NUMERIC,))
    scalar_wires = [((0, None), 2, 0, 0), ((1, None), 2, 1, 0)]
    expected = {
        "modern-scalar.ghx": (
            [SLIDER, SLIDER, ADD], [8.0, 3.5], scalar_wires, [known_types]),
        "modern-b-fanin.ghx": (
            [SLIDER, SLIDER, SLIDER, ADD], [-1.5, 6.5, 3.0],
            [((2, None), 3, 0, 0), ((1, None), 3, 1, 0), ((0, None), 3, 1, 1)],
            [known_types]),
        "modern-opaque.ghx": (
            [SLIDER, guid(900), ADD], [4.0],
            [((0, None), 1, 0, 0), ((1, 1), 2, 0, 0), ((1, 0), 2, 1, 0)],
            [((NUMERIC,), (NUMERIC, NUMERIC, guid(902))), known_types]),
        "missing-output-type.ghx": (
            [SLIDER, SLIDER, ADD], [8.0, 3.5], scalar_wires,
            [((NUMERIC, NUMERIC), ())]),
        "codec-repros/unknown-input-type.ghx": (
            [SLIDER, SLIDER, ADD], [8.0, 3.5], scalar_wires,
            [((NUMERIC, guid(903)), (NUMERIC,))]),
    }
    for name, oracle in expected.items():
        require(verify_xml(FIXTURES / name) == oracle, f"{name}: oracle mismatch")
        print(f"{name}: layout oracle OK")
    scalar = (FIXTURES / "modern-scalar.ghx").read_bytes()
    repro = (FIXTURES / "codec-repros/unknown-input-type.ghx").read_bytes()
    before = f'<item name="InputId" index="1">{NUMERIC}</item>'.encode()
    after = f'<item name="InputId" index="1">{guid(903)}</item>'.encode()
    require(scalar.count(before) == 1 and scalar.replace(before, after) == repro,
            "reproduction must differ in exactly one type ID")
    git_blob(FIXTURES / "upstream/simple_def.gh",
             "433a552ae30f821aaf61bbdc5fe0ffebc0c14565", 2817)
    git_blob(FIXTURES / "upstream/License.md",
             "f508e32eaf1d0482335462036d3bcf3af55f1118", 668)
    print("Fixture layout and provenance only; no native or Grasshopper evaluation.")


if __name__ == "__main__":
    main()
