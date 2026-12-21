#!/usr/bin/env python3
"""Independent provenance and structure check; no NODES parser dependency."""
from pathlib import Path
import hashlib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1] / "tests/fixtures/gh-ghx-import-corpus"


def guid(n):
    return f"d8c00000-0000-4000-8000-{n:012}"


def children(node, tag, name):
    return [e for e in node.findall(f"{tag}s/{tag}") if e.get("name") == name]


def field(node, name):
    items = children(node, "item", name)
    assert len(items) == 1, (node.get("name"), name)
    return items[0].text


def indexed(entries):
    assert sorted(int(e.get("index")) for e in entries) == list(range(len(entries)))
    return sorted(entries, key=lambda e: int(e.get("index")))


def archive(filename, count):
    root = ET.parse(ROOT / filename).getroot()
    assert root.tag == "Archive"
    for wrapper in root.iter():
        if wrapper.tag in {"items", "chunks"}:
            assert int(wrapper.get("count")) == len(wrapper), filename
    definition = children(root, "chunk", "Definition")[0]
    collection = children(definition, "chunk", "DefinitionObjects")[0]
    objects = indexed(children(collection, "chunk", "Object"))
    assert len(objects) == int(field(collection, "ObjectCount")) == count
    containers = [children(o, "chunk", "Container")[0] for o in objects]
    assert [field(c, "InstanceGuid") for c in containers] == [
        guid(i + 1) for i in range(count)
    ]
    return objects, containers


def ports(container, modern, direction):
    if modern:
        parent = children(container, "chunk", "ParameterData")[0]
        name = "InputParam" if direction == "input" else "OutputParam"
        found = indexed(children(parent, "chunk", name))
        assert int(field(parent, "InputCount" if direction == "input" else "OutputCount")) == len(found)
    else:
        found = indexed(children(container, "chunk", f"param_{direction}"))
    return found


def sources(port):
    entries = indexed(children(port, "item", "Source"))
    assert int(field(port, "SourceCount")) == len(entries)
    return [e.text for e in entries]


def main():
    binary = (ROOT / "gripper_export.gh").read_bytes()
    assert len(binary) == 157922
    assert hashlib.sha1(f"blob {len(binary)}\0".encode() + binary).hexdigest() == (
        "59f5c922469d7440b7be87f93765c562b6a72fd1"
    )
    assert "Gramazio Kohler Research" in (ROOT / "LICENSE-compas-fab.txt").read_text(
        encoding="utf-8"
    )

    objects, chain = archive("scalar-chain.ghx", 7)
    assert [field(o, "GUID") for o in objects] == [
        "57da07bd-ecab-415d-9d86-af36d7073abc",
        "57da07bd-ecab-415d-9d86-af36d7073abc",
        "57da07bd-ecab-415d-9d86-af36d7073abc",
        "a0d62394-a118-422d-abb3-6af115c75b25",
        "2c56ab33-c7cc-4129-886c-d5856b714010",
        "b8963bb1-aa57-476e-a20e-ed6cf635a49c",
        "3581f42a-9592-4549-bd6b-1c0fc39d067b",
    ]
    assert [field(children(c, "chunk", "Slider")[0], "Value") for c in chain[:3]] == ["8", "2", "5"]
    for i, expected in enumerate([[1, 3], [103, 2], [106, 3], [103, 106, 109]], 3):
        assert [sources(p) for p in ports(chain[i], i == 3, "input")] == [
            [guid(n)] for n in expected
        ]
    _, fan = archive("indexed-fan-in.ghx", 4)
    a, b = ports(fan[3], True, "input")
    assert [e.get("index") for e in children(a, "item", "Source")] == ["1", "0"]
    assert sources(a) == [guid(2), guid(1)]
    assert sources(b) == [guid(3)]

    objects, unknown = archive("unknown-outputs.ghx", 3)
    assert field(objects[1], "GUID") == guid(901)
    assert field(objects[1], "Lib") == guid(902)
    assert field(objects[1], "Name") == "Deconstruct Point"
    output = ports(unknown[1], True, "output")
    assert [field(p, "InstanceGuid") for p in output] == [guid(i) for i in (302, 303, 304)]
    assert [field(p, "Name") for p in output] == ["X", "Y", "Z"]
    a, b = ports(unknown[2], True, "input")
    assert sources(a) == [guid(303), guid(302)]
    assert sources(b) == [guid(999)]
    assert field(children(unknown[1], "chunk", "OpaquePluginData")[0], "Payload") == "audit-only & 未知情報"
    _, missing = archive("missing-fields.ghx", 2)
    assert not children(missing[0], "chunk", "Attributes")
    b = ports(missing[1], False, "input")[1]
    assert not sources(b) and not children(b, "chunk", "PersistentData")
    _, slider = archive("slider-settings.ghx", 1)
    settings = children(slider[0], "chunk", "Slider")[0]
    assert [field(settings, k) for k in ("Min", "Max", "Value", "Digits", "Interval", "SnapCount")] == [
        "-2.5", "12.5", "8", "3", "0", "4"
    ]
    _, foreign = archive("foreign-port-type.ghx", 3)
    data = children(foreign[2], "chunk", "ParameterData")[0]
    assert indexed(children(data, "item", "InputId"))[0].text == guid(900)
    print("Independent corpus structure and binary provenance verified (not codec compatibility).")


if __name__ == "__main__":
    main()
